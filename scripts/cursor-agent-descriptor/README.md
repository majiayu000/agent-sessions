# Cursor Agent CLI protobuf descriptor

`src/import/protocols/cursor-agent-2026.10.22.pb` is rebuilt from the installed
Cursor Agent CLI bundle; the repository ships no vendor `.proto` files. Both
scripts only parse local text and write to stdout.

1. `gen_descriptor.py` reads the bundle's compact protobuf-es specs and emits the
   transitive closure of the conversation-store root messages as a
   `FileDescriptorSet` text proto. The previous descriptor supplies the
   `google.protobuf` well-known types. If a reachable field type cannot be resolved, generation
   exits nonzero before writing a descriptor and reports the owning message and reference.
2. `merge.py` keeps definitions that upstream removed (messages, fields, enum
   values) so older stores still decode, and aborts if a number is reused with a
   different definition or a field or enum value keeps its name but changes number.

From the repository checkout, adjust `INC` and the location of the pinned `BUNDLE` for your installation. The predecessor commit must be available in the clone. The output is built in a fresh scratch directory and reported only after all steps succeed.

```sh
(
  set -eu
  repo=$(git rev-parse --show-toplevel)
  INC=/opt/homebrew/include          # contains google/protobuf/descriptor.proto
  BUNDLE="$HOME/.local/share/cursor-agent/versions/2026.10.22-27dcf5f"
  work=$(mktemp -d)
  cd "$work"
  git -C "$repo" show b2dc5254efc7f0ffdbcb3ec36f863d470a73d511:src/import/protocols/cursor-agent-2026.10.01.pb > previous.pb
  protoc -I"$INC" --decode=google.protobuf.FileDescriptorSet google/protobuf/descriptor.proto < previous.pb > old.txt
  python3 -I "$repo/scripts/cursor-agent-descriptor/gen_descriptor.py" "$BUNDLE" old.txt > new.txt
  python3 -I "$repo/scripts/cursor-agent-descriptor/merge.py" old.txt new.txt > merged.txt
  protoc -I"$INC" --encode=google.protobuf.FileDescriptorSet google/protobuf/descriptor.proto < merged.txt > candidate.tmp
  expected=7d17ec4a5ab4484799b4430bd14c1abff6e74b42
  actual=$(git -C "$repo" hash-object --stdin < candidate.tmp)
  if [ "$actual" != "$expected" ]; then
    printf 'Rebuild mismatch: expected Git blob %s, got %s\n' "$expected" "$actual" >&2
    exit 1
  fi
  mv candidate.tmp cursor-agent-NEW.pb
  printf 'Rebuilt descriptor: %s/cursor-agent-NEW.pb\n' "$work"
)
```

For 2026.10.22-27dcf5f with libprotoc 35.1 the
output is byte-identical to the committed file (SHA-1 `16f083a2…`).
The gate checks the exact committed bytes for the pinned 2026.10.22 rebuild.
For a different bundle version, this historical hash is not an acceptance
criterion: review and validate the new descriptor before recording its identity.
