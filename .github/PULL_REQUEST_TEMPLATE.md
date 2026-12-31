## Summary

<!-- Briefly describe what changed and why. -->

## Related Issues

<!-- e.g., Fixes #123 -->

## Checklist

- [ ] Scoped to a single change with minimal diff
- [ ] `cargo fmt` applied to touched files and no new `cargo clippy --all-targets` warnings introduced
- [ ] `cargo test` passes (new tests added where applicable)
- [ ] `swift build --package-path mac-shell -c release` passes (if `mac-shell/` or `slatelink_core.h` changed)
- [ ] No external CDN links, telemetry, or cloud dependencies added
- [ ] Docs (`README.md`, `ARCHITECTURE.md`, `CHANGELOG.md`) updated if behavior, flags, or APIs changed
