# Fuzz targets

- **`stdio-response`** — feeds arbitrary bytes to `read_response`, the reader
  behind every `GenericStdioAdapter` call. A subprocess that emits binary,
  dies mid-line, or never sends a newline must produce an error rather than a
  panic, and must not be buffered past `STDIO_LINE_MAX_BYTES` (64 KiB).
- **`member-spec`** — feeds arbitrary strings to `parse_member_spec`, which
  backs `--members`. Only `skill:`, `running:`, `did:`
  and `explicit:` specs may parse, and an accepted `explicit:` spec may not yield
  a member with an empty name or DID.

## Running

```sh
cargo install cargo-fuzz
rustup toolchain install nightly
cargo +nightly fuzz run stdio-response
```

With the checked-in seeds, bounded as CI runs it:

```sh
mkdir -p corpus/member-spec
  cargo +nightly fuzz run member-spec corpus/member-spec seeds/member-spec \
  -- -max_total_time=60 -rss_limit_mb=2048 -print_final_stats=1
```
