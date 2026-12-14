# RFC-0022: Game Testers — Headless `notatree-cuo` Clients on an Isolated Test Shard

- **Status:** Proposed. Concept only: nothing here is implemented in this phase of the project.
- **Owner:** `notatree-cuo` (the testers, the agent surface they drive), `notatree-uo` (the test shard, op-log checks, links to commits)
- **Depends on:** [RFC-0008](0008-op-log-ledger.md) (ticks, facts, command replay), [RFC-0017](0017-shard-client.md) §5 (the agent surface and the headless client), [RFC-0019](0019-creatures-that-wander.md) and [RFC-0020](0020-reflexes.md) (creatures), [RFC-0007](0007-autonomous-agent-swarm.md) (agents)

## Context

The owner wants automated testers of the game itself: tools and agents that log in through the headless client, `notatree-cuo -headless`, and check one system each (a combat tester, a tester for one skill, a tester for whatever the last commits changed), without touching the players or their map. This RFC fixes the concept and the tasks; building it comes later.

What exists on 2026-12-14:

1. **`notatree-cuo` already has an agent surface** (Navrey, `docs/playing.md` in that repository). `-headless` runs the real client with its window hidden. A character is driven by appending commands to a command file and read from a state file, a world file and a log, all rewritten as the game changes. A Python library (`cli/uo`) reads state, sends actions and waits on outcomes; `@script` gives a loop a lock, bounded runs and uniform exit codes. Play skills (`.claude/skills/uo-*`: navigation, combat loop, containers, death recovery…) teach an agent to play.
2. **More than one client can run at once** when each has its own four files (`-cmdfile`, `-logfile`, `-statefile`, `-worldfile`) and its own working directory, because `settings.json` (shard address, data directory) and `.env` (account) are read from there. Each client is one .NET process and needs the EA client data and SDL.
3. **The server's history is reproducible.** Every world change is a fact stamped with its tick, every cause a logged `GameCommand`, and command replay re-runs them byte for byte (RFC-0008 invariant 2). Creature randomness is a hash of serial and tick (RFC-0019 §4). Pacing is wall clock, so two runs of the same test are equal in outcome, not in timing.
4. **The server's own checks stop at the wire.** `uo-smoke` plays one fixed protocol script in CI; `uo-world` tests use a synthetic 64 × 64 map built in memory; `uo-data` can write `map*.mul` and `statics*.mul`. Nothing plays a feature through the real client and checks the world afterwards.
5. **Not built yet:** combat, skill use and gain, and `notatree-client` (RFC-0017 track B).

## Decision

### 1. Two kinds of testers

| | Tester tool | Exploring agent |
| :--- | :--- | :--- |
| What it is | A script on `cli/uo`, fixed inputs, pass or fail | A Claude session with the `uo-*` skills and a written charter |
| Repeatable | Yes, in outcome (§3) | No |
| Gives | A verdict tied to commits | A finding report |
| Decides a merge | Can, once it runs where PRs are checked (§7) | Never |

A finding from an agent becomes a tester tool before the bug is fixed (§9). That way only repeatable checks ever judge the code.

### 2. What a tester is

A tester is a folder with four parts:

1. **World setup**: the test shard's config (map region or micromap, spawn rules, accounts, starting characters and their skills).
2. **Clients**: one or more headless `notatree-cuo` instances, each with its own working directory, account and four files.
3. **Script**: a `@script` program on `cli/uo` per client, or one program driving several, written as what players do (log in, walk, attack, use a skill, lock a skill, open a paperdoll).
4. **Checks**, on both sides:
   - client side, from the state file, the world file and the log lines the skills already rely on;
   - server side, from the test shard's op-log: the facts and commands the run should have produced, and the ones it must not have;
   - always, at the end: command replay of the run's own op-log gives the same facts (RFC-0008 invariant 2), and the world rebuilt from facts equals the saved one (invariant 1). Both start from the checkpoint the test shard saved at boot and cover every command of the run. `replay_op_log` today starts at the newest checkpoint, and autosave and shutdown save newer ones, so used as it is after a run it could replay nothing; the runner needs a replay from a chosen checkpoint.

### 3. Deterministic in outcome, exact in history

The client renders frames, polls its command file and throttles steps in real time, and the shard ticks on the wall clock. A tester therefore fixes everything else: the world it starts from, the accounts, the inputs and their order (each step waits for the previous one's outcome in the state file before sending the next). Checks are about outcomes and their order, with bounded waits ("the rabbit is at least 6 tiles away within 10 s"), never about exact ticks or timestamps. The byte-exact part comes from the server: whatever happened in the run is replayed from its op-log and must reproduce.

A tester that fails only sometimes is a bug in the tester, the client or the shard, found at its root and never retried away (RFC-0007).

### 4. Isolated by construction

Testers never touch players because they never run on the live shard:

- **Test shard.** Its own `uo-server` process with a test config: loopback address, its own port, a database in a fresh temporary directory, test accounts created at boot. It never opens the live shard's database or port.
- **Test clients.** Each in its own working directory, whose `settings.json` points at the test shard and whose `.env` holds a test account, with its own four files. Never the player's default files in `/tmp`.
- **Map, phase 1:** a known region of the real terrain, read from the same client data the client uses, on the isolated shard. It is the same map as the players', but a different world: nothing a tester does reaches the live shard.
- **Map, later: micromaps.** A small facet (32 × 32 to 128 × 128) described as an ASCII grid (grass, walls, water, slopes, stairs, named marks), written as `map*.mul` and `statics*.mul` with `uo-data`'s writers and given to both the shard (as its terrain) and the clients (through a data directory that overrides those files). Every tester then starts on exactly the ground it needs.
- **Shadow shard, later.** To reproduce a bug a player reported, a copy of the live database is booted on a forked timeline branch at the reported tick (RFC-0008 phase 4b), in the temporary directory. The copy is a consistent SQLite snapshot taken while the live shard keeps writing (the online backup API or `VACUUM INTO`), never a file copy: the database runs in WAL mode, and copying the main file alone can miss committed history. The live file is only read.

### 5. Linking testers to commits

- Every tester names the RFCs it covers and the paths it watches, in both repositories.
- A run picks the testers whose RFCs appear in commit subjects since the last run (the "(RFC-0020)" convention already in use) or whose paths changed, plus a small `core` set (log in, walk, speak) that always runs. A full run covers everything.
- Every gameplay RFC lists its testers in its Rollout or Invariants, and the PR that implements the feature adds them. RFCs on tooling and governance are exempt.

### 6. First catalogue (concept)

| Area | Source | What its tester checks |
| :--- | :--- | :--- |
| Login and characters | RFC-0012, RFC-0013 | create, pick and delete a character; a wrong password is refused; five slots full |
| Movement and terrain | #9, #49 (A*) | walking over slopes and stairs; a wall blocks; running pace; a long `goto` arrives |
| Mobiles in view | RFC-0014 | two clients see each other at 18 tiles and lose each other beyond; worn items shown |
| Skills | RFC-0015 | starting skills from creation; the skill window's values; a lock survives a relog |
| Names, paperdolls, status | RFC-0016 | a click shows the name; the paperdoll opens; status bar values match the server's |
| Creatures | RFC-0019 | a spawn rule keeps its count; creatures stay still with no player near |
| Reflexes | RFC-0020 | a timid creature runs from a client at running pace; a calm one does not |
| Ground items | RFC-0021 (PR #52) | lift, drop, seen by another client, kept across a restart |
| Combat | future RFC | war mode, swings, damage, death and respawn, driven by `uo-combat-loop`; written with the combat RFC |
| One skill's use and gain | RFC-0015 phase 2 | one tester per skill system, written with it |

### 7. Where testers run

A tester needs the EA client data, .NET and SDL, none of which the repositories ship (`notatree-cuo` invariant 4). Testers therefore run on the owner's machine or on a self-hosted runner that has the data, not on GitHub's runners. `uo-smoke` stays the server's protocol check in GitHub CI. Whether `-headless` can run with no display at all (a dummy SDL video driver, or a virtual one) is the first thing to try.

### 8. Agents

- **Exploring agents** play test characters with the `uo-*` skills, on a test shard, under a charter ("try to break ground items: drop on stairs, in water, while running, two players on one item"). Runs are on demand or nightly, with token and time caps, never against the live shard.
- **What they produce** is a finding report: what happened, which characters, roughly when, and where the run's op-log is. Never a fix.
- **Tester author.** A specialist agent reads a commit's diff and its RFC and drafts the tester tools §5 and §6 call for. Its work goes through the same review and gate as any other (RFC-0007).

### 9. Procedures

These move into a guide when the first tester lands.

1. **A new feature.** Its RFC names its testers; the implementing PR adds them, tagged with the RFC and its paths, and they pass on a test shard before the PR opens.
2. **A tester fails.** Read the client checks and the op-log diff. If the RFC says the behaviour changed, the PR updates the tester and the RFC together; otherwise the code is wrong.
3. **A flaky tester.** Find what arrived in a different order, fix it at the root. No retries.
4. **An agent finding.** Replay the run's op-log to see the server side, write the smallest tester that fails, then fix. Link the finding report in the PR.
5. **A player's bug report.** Shadow shard at the reported tick (§4), reproduce, then as an agent finding.

### 10. Where this meets the performance pipeline

The performance pipeline (RAM, CPU and latency of the shard) is separate work. Both use the test shard of §4, and running many testers at once is a natural load profile; the performance work owns that mode, its metrics and thresholds. One headless `notatree-cuo` is a whole .NET process with assets loaded, so hundreds of sessions may need a lighter protocol-level client; that choice belongs to the performance work.

## Invariants (for when this is built)

1. Testers and agents run only against a test shard: loopback address, temporary database, test accounts. Nothing they run opens the live shard's database for writing or connects to its port.
2. Each test client has its own working directory and its own four files.
3. Every tester run ends with RFC-0008 invariants 1 and 2 checked on its own op-log, from the checkpoint saved at boot through the run's last command.
4. Agents never decide a merge; their findings enter only as tester tools.

## Alternatives rejected

- **A test region or facet inside the live shard.** It would share the tick loop, serials, op-log and view range with players; one bad test could reach them.
- **A new protocol-level test client first.** It would test the wire, which `uo-smoke` already covers, but not the client players use. The agent surface already exists and is built for exactly this.
- **Waiting for `notatree-client`.** Track B starts after the GPUI spike. Testers written against the agent surface carry over when track B replaces it (RFC-0017 §5).
- **LLM agents as pass or fail checks.** Not repeatable and not free.

## Tasks for later

None of these start in this phase. Each becomes one issue, one branch, one PR when the owner opens it.

| # | Task | Repository |
| :--- | :--- | :--- |
| 1 | Test shard config: loopback, temp database, test accounts and characters at boot | `notatree-uo` |
| 2 | Test client launcher: a working directory, `settings.json`, `.env` and four files per client | `notatree-cuo` |
| 3 | Try `-headless` with no display | `notatree-cuo` |
| 4 | Tester layout and runner: world setup, clients, script, both checks, replay check, verdict | both |
| 5 | `core` testers: log in, walk, speak | `notatree-cuo` |
| 6 | Testers for RFC-0012 to RFC-0016 | `notatree-cuo` |
| 7 | Testers for RFC-0019, RFC-0020 and the A* | `notatree-cuo` |
| 8 | Selection by commits and paths | both |
| 9 | Micromaps written as MUL for shard and client | `notatree-uo` (`uo-data`), `notatree-cuo` |
| 10 | Exploration charters, finding report format, tester author agent | `notatree-cuo` |
| 11 | Self-hosted runner with client data | both |
| 12 | Shadow shard from a database copy | `notatree-uo` |

## Open questions

- Can `-headless` run with no display, so a runner needs no desktop?
- Can the client take micromap files through its data directory or `files_override` in `settings.json`, with the rest of the EA data unchanged?
- Should tester tools live under `notatree-cuo/tests/` or as skills under `.claude/skills/`?
- Which models and budget for exploring agents, and where do finding reports go (issues, or files in the repository)?
