---
applyTo: "**/*.rs"
---

# Rust Review Bar

- **Zero `unwrap()` in production paths**: `unwrap_used = "deny"` is enabled workspace-wide. Reject panicking indexing (`buf[i]` without verified bounds) on network input.
- **No `unsafe`**: Workspace forbids `unsafe_code`. Never allow `#[allow(unsafe_code)]` without an approved RFC.
- **Bounded memory on untrusted input**: Every buffer growth, queue, or `Vec::with_capacity` driven by client bytes MUST be capped against protocol maximums (`MAX_PACKET_SIZE = 65_535`).
- **Tests**: New packet codecs need round-trip + truncated/malformed input tests. Tests MUST NOT write outside `std::env::temp_dir()`.
