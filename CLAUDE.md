# CLAUDE.md

Read [AGENTS.md](AGENTS.md) first: it explains the layout, the rules and how to add a plugin.

Quick checks before finishing any change:

```
cargo fmt
cargo clippy --all-targets   # no warnings
cargo test
```

Use `HUBBA_DATA_DIR=/tmp/hubba-test` when running the app or `hubba mcp` so real data isn't touched.
