# AGENTS.md — `uo-smoke`

- **Role**: Headless ClassicUO wire-protocol smoke client executed by `cargo xtask smoke` and `.github/workflows/smoke.yml`.
- **Execution modes**:
  - `--self-hosted`: boots an in-process `uo-world` shard on `127.0.0.1:0` and connects over real TCP loopback.
  - `--addr <ip:port>`: connects to an externally running `uo-server` instance.
- **Wire invariants verified end-to-end (RFC-0002)**:
  - Login phase (`0xEF` + `0x80` -> `0xA8` -> `0xA0` -> `0x8C`) is strictly **uncompressed**.
  - Raw `0xA8` Server List frame MUST encode IPv4 octets in **reversed** order (`[d, c, b, a]`, e.g. `[1, 0, 0, 127]` for `127.0.0.1`).
  - Raw `0x8C` Play Server Relay frame MUST encode IPv4 octets in **normal** network order (`[a, b, c, d]`, e.g. `[127, 0, 0, 1]`).
  - Game phase opens a fresh TCP socket, writes raw 4-byte `auth_id` (BE) + 65-byte `0x91`, and immediately activates `uo_crypto::huffman::HuffmanDecoder` on all subsequent `S -> C` reads.
  - Packet framing consults `uo_types::packet_table::PacketLengthTable::for_version(ClientVersion::DEFAULT_CLASSIC_UO)` — never hardcode packet sizes ad-hoc.
  - Verifies post-`0x91` handshake (`0xB9` 5-byte extended, `0xA9` 7.0.13.0+ Character List), world entry (`0x5D` -> `0x1B`, `0xBF(0x08)`, `0x20`, `0x55`, welcome `0xAE`), `0x73` ping echo, `0x02` turn/step/bad-seq `0x21` reject + seq-0 recovery `0x22`, and `0xAD` -> `0xAE` Unicode speech echo.
- **Safety**: Inherits workspace lints (`unsafe_code = "forbid"`, no `unwrap()`/`expect()`). Every socket read uses an explicit timeout so hung servers fail fast in CI.

## `--json-bot` playtest contract (RFC-0006 B6 seed of `GameCommand -> ObservationDigest`)

- **CLI**: `uo-smoke --json-bot [--self-hosted | --connect <host:port>] [--account <name>]` (default: self-hosted shard, account `bot`, password = account). stdout carries **only** JSON lines; diagnostics go to stderr. Exit `0` after `quit`/stdin EOF, `1` on login failure or server disconnect. The default smoke path (no `--json-bot`) is unchanged.
- **Loop**: one 50 ms bot `tick`; server frames, ticks and stdin are awaited together (never blocks on stdin). Commands are read only once in-world and one at a time: each processed input line yields exactly **one** `observation`, emitted when the command's reply arrives or after 20 ticks (`timed_out: true`). Blank lines are ignored. Lines > 4096 bytes are discarded with an `error`.
- **Commands** (stdin, one JSON object per line; unknown fields rejected; optional `"id"` of any JSON type is echoed in the resulting `observation`):

| `cmd` | Fields | Wire | Settles on |
| :--- | :--- | :--- | :--- |
| `walk` | `dir` (`north`,`northeast`,`east`,`southeast`,`south`,`southwest`,`west`,`northwest`; aliases `n`/`ne`/…, `right`/`down`/`left`/`up`), `run` (bool, default `false`) | `0x02` (bot tracks `MoveSequence`) | `moved` with same `move_seq` or any `move_rejected` |
| `say` | `text` (1..=256 chars) | `0xAD` | own `speech` echo with same text |
| `ping` | — | `0x73` (seq auto-increments) | `ping_ack` |
| `wait` | `ticks` (default 1, max 12000) | — | after `ticks` ticks (`timed_out: false`) |
| `observe` | — | — | immediately |
| `quit` | — | closes socket | immediately, then `disconnected` |

- **Events** (stdout): every object has `seq` (strictly increasing from 1), `tick` (non-decreasing) and `type`. Serials are `"0x%08X"` strings; `pos` is `{x,y,z}`; `facing` uses the `dir` names; `facet` is lowercase (`felucca`, …).

| `type` | Fields | Source |
| :--- | :--- | :--- |
| `login_ok` | `account`, `character`, `shard` | `0xA8`/`0x8C`/`0x91` -> `0xB9`+`0xA9` |
| `entered_world` | `serial`, `pos`, `facing`, `facet`, `body` | `0x1B`+`0xBF.8`+`0x20` on `0x55` |
| `moved` | `move_seq`, `pos`, `facing`, `running`, `turned` | `0x22`; `pos` is client-predicted (turn = no step; Z kept) |
| `move_rejected` | `move_seq`, `pos`, `facing` | `0x21` (authoritative pos; sequence resets to 0) |
| `speech` | `serial`, `name`, `text`, `msg_type`, `hue`, `own` | `0xAE` |
| `ping_ack` | `ping_seq` | `0x73` |
| `object_enter` | `serial`, `packet` (`0x77`/`0x78`/`0x1A`/`0xF3`), `pos?` | first sighting |
| `object_moved` | `serial`, `pos`, `facing` | `0x77` for a known serial |
| `object_leave` | `serial` | `0x1D` |
| `packet` | `id`, `len` | any other frame (informational) |
| `error` | `message` | malformed JSON / unknown `cmd` / bad field / oversized line — never fatal |
| `observation` | `cmd?`, `id?`, `timed_out`, `in_world`, `serial`, `pos`, `facing`, `facet`, `known_objects`, `next_move_seq`, `pending_moves` | after every input line |
| `disconnected` | `reason` (`quit`, `input closed`, or the error) | always the last event |

- **Tests**: `json_bot::tests` drives the bot over in-process `tokio::io::duplex` stdin/stdout against a self-hosted shard (login -> enter -> turn/step -> say -> ping -> bad input -> wait -> quit).
