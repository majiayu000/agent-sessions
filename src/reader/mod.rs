pub(crate) mod input;
mod options;
mod stream;
use crate::parser::State;
use crate::{
    Agent, Event, FileKind, Located, MessageProvenance, ReadError, Role, SessionFile, StreamError,
    WithMessageProvenance,
};
pub use options::*;
use std::{
    collections::VecDeque,
    fs::File,
    io::{BufRead, BufReader},
};

/// Stateful forward-only reader. Always inspect finish() after consuming events.
pub struct SessionReader<R = BufReader<File>> {
    source: R,
    agent: Agent,
    opts: ReadOptions,
    state: State,
    summary: ReadSummary,
    pending: VecDeque<Located<Event>>,
    ended: bool,
    checkpoint: Option<u64>,
    file_sidechain: bool,
    scratch: Vec<u8>,
    // None keeps the ordinary decoding path; Some is record-local evidence.
    message_provenance: Option<MessageProvenance>,
}

pub fn read(file: &SessionFile, opts: &ReadOptions) -> Result<SessionReader, ReadError> {
    #[cfg(not(feature = "native-database"))]
    if file.agent.database_only() {
        return Err(crate::import::database_disabled());
    }
    opts.validate()?;
    let source = File::open(&file.path).map_err(ReadError::Io)?;
    let metadata = source.metadata().map_err(ReadError::Io)?;
    if let Some(limit) = opts.max_file_bytes
        && opts.stop_at_byte.unwrap_or(metadata.len()) > limit
    {
        return Err(ReadError::TooLarge { limit });
    }
    let mut reader = read_from(file.agent, BufReader::new(source), opts)?;
    reader.file_sidechain = file.kind == FileKind::Subagent;
    Ok(reader)
}

/// The supplied reader must start at record zero. Cumulative-only usage needs
/// the whole prefix; this API does not infer a baseline from an arbitrary seek.
pub fn read_from<R: BufRead>(
    agent: Agent,
    source: R,
    opts: &ReadOptions,
) -> Result<SessionReader<R>, ReadError> {
    #[cfg(not(feature = "native-database"))]
    if agent.database_only() {
        return Err(crate::import::database_disabled());
    }
    opts.validate()?;
    if !agent.streaming() {
        return Err(ReadError::InvalidOptions(
            "use import_session for this source format",
        ));
    }
    Ok(SessionReader {
        source,
        agent,
        opts: opts.clone(),
        state: State {
            codex_content: opts.codex_content,
            ..Default::default()
        },
        summary: ReadSummary::default(),
        pending: VecDeque::new(),
        ended: false,
        checkpoint: None,
        file_sidechain: false,
        scratch: Vec::new(),
        message_provenance: None,
    })
}

impl<R: BufRead> SessionReader<R> {
    /// Does not drain unread data. StoppedEarly is retained unless next() reached
    /// EOF or yielded a fatal error / explicit incomplete-tail result.
    pub fn finish(self) -> ReadSummary {
        self.summary
    }
    pub fn summary(&self) -> &ReadSummary {
        &self.summary
    }
    fn deliver(&mut self) -> Option<Located<Event>> {
        let event = self.pending.pop_front();
        if self.pending.is_empty()
            && let Some(end) = self.checkpoint.take()
        {
            self.summary.last_complete_byte = end;
        }
        event
    }
}

/// Forward-only typed reader with opt-in native message provenance.
/// Framing, event masks, source locations and completion policy are identical
/// to [`SessionReader`]; no events are filtered out.
pub struct MessageProvenanceReader<R = BufReader<File>> {
    inner: SessionReader<R>,
}

/// Read a file with explicit message provenance, preserving file-sidechain
/// metadata and all the ordinary reader's limits.
pub fn read_with_message_provenance(
    file: &SessionFile,
    opts: &ReadOptions,
) -> Result<MessageProvenanceReader, ReadError> {
    read(file, opts).map(MessageProvenanceReader::new)
}

/// Read from record zero with explicit message provenance.
pub fn read_from_with_message_provenance<R: BufRead>(
    agent: Agent,
    source: R,
    opts: &ReadOptions,
) -> Result<MessageProvenanceReader<R>, ReadError> {
    read_from(agent, source, opts).map(MessageProvenanceReader::new)
}

impl<R: BufRead> MessageProvenanceReader<R> {
    fn new(mut inner: SessionReader<R>) -> Self {
        inner.message_provenance = Some(MessageProvenance::Unspecified);
        Self { inner }
    }

    /// Does not drain unread records; same semantics as [`SessionReader::finish`].
    pub fn finish(self) -> ReadSummary {
        self.inner.finish()
    }

    pub fn summary(&self) -> &ReadSummary {
        self.inner.summary()
    }
}

impl<R: BufRead> Iterator for MessageProvenanceReader<R> {
    type Item = Result<WithMessageProvenance<Located<Event>>, StreamError>;

    fn next(&mut self) -> Option<Self::Item> {
        self.inner.next().map(|event| {
            event.map(|item| WithMessageProvenance {
                message_provenance: if matches!(&item.value, Event::Message(m) if m.role == Role::User) {
                    self.inner.message_provenance.unwrap_or_default()
                } else {
                    MessageProvenance::Unspecified
                },
                item,
            })
        })
    }
}
