<!-- Written by `cargo xtask docs` from the source code. Do not edit by hand. -->

# uo-crypto

Written from the comments and constants of the code, which own what is said here. To change a line, change it there and run `cargo xtask docs`.

Ultima Online wire compression (static Huffman) and stream encryption.

## Files

| File | What it is |
| --- | --- |
| [`game_cipher.rs`](../../../crates/uo-crypto/src/game_cipher.rs) | Ultima Online game-phase stream encryption (Twofish + MD5). |
| [`huffman.rs`](../../../crates/uo-crypto/src/huffman.rs) | Exact Ultima Online static Huffman encoder (ModernUO) and decoder (ClassicUO). |
| [`lib.rs`](../../../crates/uo-crypto/src/lib.rs) | Ultima Online wire compression (static Huffman) and stream encryption. |
| [`login_cipher.rs`](../../../crates/uo-crypto/src/login_cipher.rs) | Ultima Online Login XOR stream cipher & version-derived key schedule. |

## Numbers

The constants of each file, as it writes them. To change one, change it there. A tick is a twentieth of a second.

### `game_cipher.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `CIPHER_TABLE_SIZE` | `256` | Size in bytes of the Twofish-encrypted XOR table driving the `C -> S` stream. |
| `XOR_KEY_SIZE` | `16` | Size in bytes of the MD5-derived key driving the `S -> C` stream. |
| `GAME_LOGIN_LENGTH` | `65` | Total size in bytes of the `0x91` Game Server Login packet probed by `GameCipher::try_detect`. |
| `GAME_LOGIN_PACKET_ID` | `0x91` | Packet ID of the `0x91` Game Server Login packet. |
| `BLOCK_SIZE` | `16` | Twofish block size in bytes. |
