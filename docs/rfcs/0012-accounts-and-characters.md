# RFC-0012: Accounts with Passwords and Characters That Stay in the World

- **Status:** Accepted (2026-12-11)
- **Amended by:** [RFC-0013](0013-character-creation.md) §1 and §3 (five character slots; a character is made on the creation screen, and `0x5D` only picks one)
- **Owner:** `uo-world` (login flow, password checks), `uo-ecsr` (`PlayerCharacter`, character commands), `uo-db` (accounts table, op-log codes)
- **Depends on:** RFC-0002 (login relay), RFC-0008 (op-log, session mobiles)

## Context

Until now (2026-12-11) the shard had no real login:

1. **Any name and password entered.** `0x80` ignored the password, and `dev_accept_any_auth` let a `0x91` in without the relay. The `accounts` table existed in `uo-db` but nothing checked it.
2. **A player's mobile lived only as long as its connection.** `0x5D` spawned a fresh mobile (`EnterWorld`) and disconnecting despawned it (`LeaveWorld`). RFC-0008 kept these *session mobiles* out of checkpoints and out of the logged facts, "until characters are bound to accounts".
3. **Anyone could grow the op-log.** Every login logged commands for an anonymous mobile; RFC-0008 phase 4e (a bound per session) waits on accounts.

## Decision

### 1. Passwords are Argon2id hashes, checked off the tick loop

- `accounts.password_hash` stores an Argon2id PHC string (`$argon2id$v=19$...`, `argon2` crate defaults). The string carries its salt and cost, so raising the cost later still verifies old hashes. The plain password is never stored or logged.
- Hashing is slow on purpose (tens of milliseconds), so it never runs on the shard loop. The loop looks the account up, then `accounts::spawn_check` runs the hash on tokio's blocking pool and sends a `PasswordCheck` back through a channel. The loop queues it in the inbox (`ShardEvent::Password`) and applies it between ticks, like a packet. Only the loop writes accounts, so what it read before the check still holds when the result arrives, unless the result says otherwise (then the login is refused and the client tries again).
- Account names are compared exactly, as `uo-db` already did.

### 2. Where the password is checked

| Packet | With a database | Without a database |
| :--- | :--- | :--- |
| `0x80` account login | check the password; send `0xA8` only after it passes | `0xA8` at once (guest) |
| `0xA0` select server | refused unless the `0x80` check passed; the one-time `auth_id` carries the account | as before |
| `0x91` game login via relay | the `auth_id` must be live and the `0x91` must carry the same account name and password as the `0x80` | as before |
| `0x91` without relay (`dev_accept_any_auth`) | check the `0x91` password | accepted (guest) |
| `0x5D` play character | refused unless the session is the account's game session | as before |

Rejections use `0x82`: `BadPassword` for a wrong password (or a `0x91` that does not match its `0x80`), `Invalid` for an unknown account (with auto-creation off), an empty new password or a name a client cannot send, `InUse` when the account is already playing, `Blocked` after too many wrong passwords or new accounts, `BadComm` when the shard is busy checking passwords or for internal errors.

The relay `auth_id` is not a credential on its own:

- It is drawn from the operating system's random source, so one client's id says nothing about any other.
- It is good for one use within 30 seconds; expired ids are dropped whenever a new one is handed out or a `0x91` arrives.
- With a database, the `0x80` check keeps a fast digest (BLAKE2s) of the password in memory, and the `0x91` must carry the same account name and a password with the same digest. This costs no second Argon2 run.

A connection logs in once: a `0x80` or `0x91` on a connection that already has an account or is in the game closes it. So a game connection cannot switch accounts, and `online_accounts` stays the one record of who plays which account.

### 2a. Login limits

Argon2id is slow by design, so password checks are rationed (`login_guard`, in memory, reset at boot):

- At most 4 checks run at once on the shard, and one per address. A login over the limit gets `BadComm` and can try again.
- 5 wrong passwords for an account, or from an address, within 10 minutes refuse that account or address with `Blocked` until 10 minutes after the first of them. A right password clears the account's count, not the address's.
- An address creates at most 3 accounts per hour on first login (`auto_create_accounts`).
- `--add-account` and `--reset-password` refuse a name or password a client cannot send: longer than 30 characters, outside Latin-1, or with a control character.

### 3. A new account is created on its first login, unless switched off

- `ShardConfig::auto_create_accounts` (TOML `auto_create_accounts`, default `true`): an unknown name with a non-empty password creates the account with that password. `uo_db::WorldDb::create_account` never touches an existing row, so a login can never replace someone's password.
- With it `false`, only accounts made beforehand log in: `uo-server --add-account <name>` (password on stdin) creates one and `--reset-password <name>` replaces a password. Both open the database as its writer, so the shard must be stopped.
- An account row without a password (made by `upsert_account(name, None)`) takes the password of its first login.

### 4. One character per account, kept in the world while offline

> Amended by [RFC-0013](0013-character-creation.md) §1 and §3: an account has five slots, a character is made on the creation screen, and `0x5D` only picks one. The fourth bullet's first sentence is kept for history; the rest of this section still holds.

- A character is a mobile with the `PlayerCharacter { account, slot, online }` component, stored like any other component (JSON by type name, no migration).
- Three commands join the op-log (codes never renumbered): `CreateCharacter { account, slot, name }` (104; spawns from `"Human"` at the spawn point, offline), `LogIn { mobile }` (105) and `LogOut { mobile }` (106). Logging out first rolls back an item the character was holding.
- An offline character stays in the world and in every save, but is left out of the spatial grid: nobody sees it, it blocks nobody and it hears nothing. Logging in puts it back where it left.
- `0x5D` with an account logs in slot 0, creating it on the first login with the account's name; the character list shows that character's name. A guest (no database) still gets a session mobile through `EnterWorld` / `LeaveWorld`.
- One session per account: a second login while the account is playing is refused with `InUse`. The shard learns of a disconnect only on its next tick, so a client that reconnects at once may need to try again.
- At boot, any character still marked online (only a crash leaves one) is logged out before the first tick. At shutdown, every character is logged out in a tick of its own, so the final checkpoint and the op-log agree.

### 5. What changes for RFC-0008

- Characters are not session mobiles: their facts are logged and they are saved in checkpoints. `save_world` now leaves out only the guest mobiles in `session_mobiles`, not every mobile bound to a session.
- `EnterWorld` / `LeaveWorld` stay in the op-log for guests and for logs written before this RFC, so old databases still replay.

## Alternatives rejected

- **bcrypt or scrypt.** Argon2id is the current recommendation for password storage, and the `argon2` crate is pure Rust under MIT/Apache-2.0.
- **Hashing on the loop.** A login would stall every player for a tick or more.
- **Despawning a character on logout and spawning it again on login.** Its serial, items and relations would change at every login, and history would show it vanishing.
- **Several characters per account now.** Needs the character creation and selection screens (`0xF8`, slots in `0xA9`); that is the next step, and `PlayerCharacter::slot` already has room for it.

## Invariants

1. The shard never stores, logs or sends a plain password; only the Argon2id hash is stored.
2. No password is hashed or verified on the shard loop.
3. With a database, no session reaches the world without a checked password, and a relay `auth_id` alone never logs in.
4. An account has at most one session in the world.
5. An offline character is in every save and never in the spatial grid.

## Follow-ups

- Character creation screen: slots, name and appearance (`0xF8`, `0x00`), several characters per account. Done in RFC-0013, which replaces the automatic creation on the first `0x5D`.
- RFC-0008 phase 4e: a bound on how much one session can append to the log, now that sessions belong to accounts.
- A GM role on accounts, for in-game account commands.
- Login limits that outlive a restart, and configurable ones, if the in-memory defaults prove too strict or too loose.
