use crate::{Agent, DiscoverError, DiscoverOperation, FileKind, Roots};
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
};

#[derive(Debug, Clone, Default)]
pub struct DiscoverFilter {
    pub agents: Vec<Agent>,
    pub include_subagents: bool,
    pub modified_after: Option<SystemTime>,
}
#[derive(Debug, Clone)]
pub struct SessionFile {
    pub agent: Agent,
    pub path: PathBuf,
    pub kind: FileKind,
    pub size: u64,
    pub modified: SystemTime,
}
#[derive(Debug, Default)]
pub struct Discovery {
    pub files: Vec<SessionFile>,
    pub errors: Vec<DiscoverError>,
}

impl SessionFile {
    /// Explicit host selection for hooks and nonstandard roots.
    pub fn inspect(agent: Agent, path: impl Into<PathBuf>) -> io::Result<Self> {
        Self::inspect_relative(agent, path.into(), None).map_err(|(_, source)| source)
    }

    // Configured roots define the beginning of the native session layout.
    // Explicit path inspection intentionally keeps its original classification.
    fn inspect_relative(
        agent: Agent,
        path: PathBuf,
        root: Option<&Path>,
    ) -> Result<Self, (PathBuf, io::Error)> {
        let meta = match fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(source) => return Err((path, source)),
        };
        if !meta.is_file() {
            return Err((
                path,
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "session path is not a regular file",
                ),
            ));
        }
        let scope = root
            .and_then(|r| path.strip_prefix(r).ok())
            .unwrap_or(&path);
        let kind = if scope.components().any(|p| p.as_os_str() == "subagents") {
            FileKind::Subagent
        } else {
            FileKind::Main
        };
        let modified = match meta.modified() {
            Ok(modified) => modified,
            Err(source) => return Err((path, source)),
        };
        Ok(Self {
            agent,
            path,
            kind,
            size: meta.len(),
            modified,
        })
    }
}

fn scan_roots(roots: &Roots) -> Vec<(Agent, PathBuf)> {
    let mut result = Vec::new();
    if let Some(root) = &roots.claude {
        result.push((Agent::ClaudeCode, root.join("projects")));
    }
    if let Some(root) = &roots.codex {
        for subdir in ["sessions", "archived_sessions"] {
            result.push((Agent::Codex, root.join(subdir)));
        }
    }
    result
}

/// Classify a known path lexically under configured roots, preserving IO errors.
/// Paths containing parent components are rejected rather than escaping a root.
pub fn classify(path: &Path, roots: &Roots) -> io::Result<Option<SessionFile>> {
    if path
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "parent path component",
        ));
    }
    if path.extension().is_none_or(|e| e != "jsonl") {
        return Ok(None);
    }
    for (agent, root) in scan_roots(roots) {
        if path.starts_with(&root) {
            return SessionFile::inspect_relative(agent, path.to_owned(), Some(&root))
                .map(Some)
                .map_err(|(_, source)| source);
        }
    }
    Ok(None)
}

pub fn discover(roots: &Roots, filter: &DiscoverFilter) -> Discovery {
    let mut result = Discovery::default();
    for (agent, root) in scan_roots(roots) {
        scan_directory(agent, &root, filter, true, &mut result);
    }
    sort_files(&mut result);
    result
}

/// Scan an explicitly selected directory recursively. Unlike configured default
/// roots, a missing directory is reported in `errors`. Symlinks are not followed.
/// Subagent exclusion applies to descendant directories named `subagents`;
/// an explicitly selected root remains eligible regardless of its ancestors.
pub fn discover_directory(agent: Agent, root: &Path, filter: &DiscoverFilter) -> Discovery {
    let mut result = Discovery::default();
    scan_directory(agent, root, filter, false, &mut result);
    sort_files(&mut result);
    result
}

fn scan_directory(
    agent: Agent,
    root: &Path,
    filter: &DiscoverFilter,
    optional: bool,
    result: &mut Discovery,
) {
    if !filter.agents.is_empty() && !filter.agents.contains(&agent) {
        return;
    }
    let configured_root = optional.then_some(root);
    let skip_tagged_subagents = optional && !filter.include_subagents;
    let mut pending = vec![(root.to_path_buf(), optional)];
    while let Some((dir, optional)) = pending.pop() {
        let metadata = match fs::symlink_metadata(&dir) {
            Ok(m) => m,
            Err(e) if optional && e.kind() == io::ErrorKind::NotFound => continue,
            Err(source) => {
                result.errors.push(DiscoverError {
                    agent,
                    path: dir,
                    source,
                    operation: DiscoverOperation::DirectoryMetadata,
                });
                continue;
            }
        };
        if metadata.is_symlink() {
            continue;
        }
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(source) => {
                result.errors.push(DiscoverError {
                    agent,
                    path: dir,
                    source,
                    operation: DiscoverOperation::ReadDirectory,
                });
                continue;
            }
        };
        for entry in entries {
            let entry = match entry {
                Ok(e) => e,
                Err(source) => {
                    result.errors.push(DiscoverError {
                        agent,
                        path: dir.clone(),
                        source,
                        operation: DiscoverOperation::ReadEntry,
                    });
                    continue;
                }
            };
            let path = entry.path();
            let ty = match entry.file_type() {
                Ok(ty) => ty,
                Err(source) => {
                    result.errors.push(DiscoverError {
                        agent,
                        path,
                        source,
                        operation: DiscoverOperation::FileType,
                    });
                    continue;
                }
            };
            if ty.is_dir() {
                if filter.include_subagents || entry.file_name() != "subagents" {
                    pending.push((path, false));
                }
            } else if ty.is_file() && is_session_path(agent, root, &path) {
                match SessionFile::inspect_relative(agent, path, configured_root) {
                    Ok(file)
                        if filter.modified_after.is_none_or(|t| file.modified >= t)
                            && (!skip_tagged_subagents || file.kind == FileKind::Main) =>
                    {
                        result.files.push(file)
                    }
                    Ok(_) => {}
                    Err((path, source)) => result.errors.push(DiscoverError {
                        agent,
                        path,
                        source,
                        operation: DiscoverOperation::InspectFile,
                    }),
                }
            }
        }
    }
}

fn is_session_path(agent: Agent, root: &Path, path: &Path) -> bool {
    let name = path.file_name().and_then(|v| v.to_str()).unwrap_or("");
    let ext = path.extension().and_then(|v| v.to_str()).unwrap_or("");
    // Native log names only have meaning within the selected scan root.
    let has_log_component = |names: &[&str]| {
        root.file_name()
            .into_iter()
            .chain(
                path.strip_prefix(root)
                    .unwrap_or(path)
                    .components()
                    .map(|p| p.as_os_str()),
            )
            .any(|p| p.to_str().is_some_and(|name| names.contains(&name)))
    };
    match agent {
        Agent::ClaudeCode | Agent::Codex | Agent::Pi | Agent::CodeBuddy | Agent::IFlow => {
            ext == "jsonl"
        }
        Agent::QwenCode => {
            ext == "jsonl"
                && path
                    .parent()
                    .and_then(Path::file_name)
                    .is_some_and(|v| v == "chats")
        }
        Agent::GeminiCli => name.starts_with("session-") && matches!(ext, "json" | "jsonl"),
        Agent::KimiCli => name == "wire.jsonl",
        Agent::CopilotCli => name == "events.jsonl",
        Agent::Cline | Agent::RooCode => name == "api_conversation_history.json",
        Agent::OpenCode => matches!(ext, "json" | "db"),
        Agent::Goose => matches!(ext, "json" | "db"),
        Agent::Continue => ext == "json" && name != "sessions.json",
        Agent::Cursor => name == "state.vscdb",
        Agent::Grok => name == "updates.jsonl",
        Agent::ClineCli => name.ends_with(".messages.json"),
        Agent::Hermes => name == "state.db" || (name.starts_with("session_") && ext == "json"),
        Agent::WorkBuddy => ext == "jsonl" && !has_log_component(&["audit-log", "logs"]),
        Agent::Qoder => ext == "jsonl" && !has_log_component(&["logs"]),
        Agent::ZCode => name == "db.sqlite",
        Agent::Crush => name == "crush.db",
        Agent::OpenHands => name == "base_state.json",
        Agent::GrokBot => ext == "blob" && grokbot_transcript_name(path),
        Agent::CursorCli => name == "store.db",
        Agent::Zed => name == "threads.db" || ext == "json",
        Agent::Warp => name == "warp.sqlite",
        Agent::Antigravity => name.ends_with(".trajectory.json"),
    }
}
fn sort_files(result: &mut Discovery) {
    result.files.sort_by(|a, b| a.path.cmp(&b.path));
    result
        .files
        .dedup_by(|a, b| a.path == b.path && a.agent == b.agent);
}

// Grok Bot filenames are the unpadded RFC 4648 base32 persistence keys.
// Select transcript replicas without opening unrelated account/settings blobs.
fn grokbot_transcript_name(path: &Path) -> bool {
    let Some(stem) = path.file_stem().and_then(|v| v.to_str()) else {
        return false;
    };
    let mut bits = 0_u32;
    let mut count = 0_u32;
    // Normal filesystem component limits keep the decoded key small. Keep
    // discovery allocation-free here, with an exact-sized fallback for longer
    // lexical paths so no arbitrary key-length limit changes the result.
    let decoded_len = stem.len() / 8 * 5 + stem.len() % 8 * 5 / 8;
    let mut scratch = [0_u8; 160];
    let mut overflow;
    let bytes = if decoded_len <= scratch.len() {
        &mut scratch[..decoded_len]
    } else {
        overflow = vec![0; decoded_len];
        &mut overflow[..]
    };
    let mut filled = 0;
    for byte in stem.bytes() {
        let n = match byte.to_ascii_uppercase() {
            b'A'..=b'Z' => byte.to_ascii_uppercase() - b'A',
            b'2'..=b'7' => byte - b'2' + 26,
            _ => return false,
        };
        bits = (bits << 5) | u32::from(n);
        count += 5;
        if count >= 8 {
            count -= 8;
            bytes[filled] = (bits >> count) as u8;
            filled += 1;
            bits &= (1 << count) - 1;
        }
    }
    // A canonical unpadded key leaves at most four zero fill bits.
    // Other tails cannot have been produced by encoding whole bytes.
    count < 5
        && bits == 0
        && std::str::from_utf8(&bytes[..filled]).is_ok_and(|v| v.contains(".transcript.replicas."))
}

#[cfg(test)]
mod grokbot_filename_tests {
    use super::*;

    #[test]
    fn oversized_lexical_stem_preserves_decoding_and_validation() {
        // 264 'A's decode to 165 NUL bytes on a byte boundary, followed
        // by RFC4648 base32(".transcript.replicas.").
        let stem = format!("{}FZ2HEYLOONRXE2LQOQXHEZLQNRUWGYLTFY", "A".repeat(264));
        assert!(grokbot_transcript_name(Path::new(&format!("{stem}.blob"))));
        assert!(!grokbot_transcript_name(Path::new(&format!(
            "{stem}0.blob"
        ))));
        assert!(!grokbot_transcript_name(Path::new(&format!(
            "{}.blob",
            "A".repeat(300)
        ))));
    }
}
