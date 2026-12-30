//! Sessions: account login, the relay to the game server, characters (create, pick,
//! delete), entering the world, and leaving it.

use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use tokio::time::Instant;
use tracing::{debug, error, info, warn};
use uo_ecsr::{CommandRejection, GameCommand};
use uo_net::SessionId;
use uo_protocol::{
    CharacterCreation, CharacterSlot, CityEntry, DeleteCharacterRefusal, LoginPopup,
    LoginRejectReason, ServerPacket, ShardEntry,
};
use uo_types::{Capabilities, ClientVersion, Facet, Point3D, Serial};

use crate::accounts::{
    AfterCheck, CheckOutcome, CheckRequest, PasswordCheck, credential_problem, digests_match,
    password_digest,
};
use crate::chemistry::Place;
use crate::login_guard::Refusal;
use crate::sky::personal_light;
use crate::state::{AUTH_ID_TTL, PendingAuth, ShardState};
use crate::tick::rules;
use crate::{accounts, appearance, healing};

/// Standard modern UO expansion bitmask sent in `0xB9` SupportedFeatures.
pub(crate) const SUPPORTED_FEATURES_FLAGS: u32 = 0x0003_801F;

/// Capability bits this shard uses (RFC-0017 §3). A session gets the bits it announced and
/// this set holds; each capability-gated feature adds its bit here when it lands, and until then
/// its bit goes unanswered and the client keeps the vanilla behaviour.
pub(crate) const SHARD_CAPABILITIES: Capabilities = Capabilities::SKILLS_EXT
    .union(Capabilities::BODY_SCALE)
    .union(Capabilities::MIASMA_GREY)
    .union(Capabilities::UI_TREE)
    .union(Capabilities::MENU_TEXT)
    .union(Capabilities::BIM_STRUCTURES)
    .union(Capabilities::FIELD_OF_VIEW)
    .union(Capabilities::MAP_DEFS);

/// Character list flags sent in `0xA9`: `0x10`, as many slots as the list shows; `0x08`, context
/// menus (`context_menu.rs`), and `0x20`, tooltips (`tooltips.rs`), both of which the client asks
/// for only when it is told of them.
pub(crate) const CHARACTER_LIST_FLAGS: u32 = 0x0000_0038;

/// A text the client has and that says nothing. For a number it does not have it shows an error.
const EMPTY_CLILOC: u32 = 1_005_008;

/// Character slots per account, as the `0xA9` list shows them (RFC-0013).
pub(crate) const CHARACTER_SLOTS: u8 = 5;

/// Refused creations or deletions a connection may have before it is closed (RFC-0013 §5).
pub(crate) const MAX_REFUSED_CHARACTER_REQUESTS: u8 = 3;

impl ShardState {
    /// A fresh relay `auth_id`: random, so one client's id says nothing about another's
    /// (RFC-0012). Expired relays are dropped first.
    pub(crate) fn next_auth_id(&mut self) -> u32 {
        self.forget_expired_auth();
        loop {
            let candidate = accounts::random_u32();
            if is_valid_auth_id(candidate) && !self.pending_auth.contains_key(&candidate) {
                return candidate;
            }
        }
    }

    pub(crate) fn forget_expired_auth(&mut self) {
        let now = Instant::now();
        self.pending_auth
            .retain(|_, p| now.saturating_duration_since(p.issued) < AUTH_ID_TTL);
    }

    /// Logs out every character the world has online, and returns how many there were. At
    /// boot, only a shard that stopped without logging its players out (a crash) leaves any,
    /// and nobody plays them now; at shutdown, it saves everyone logged out.
    pub(crate) fn log_out_characters(&mut self) -> usize {
        let online: Vec<Serial> = self
            .world
            .characters()
            .into_iter()
            .filter(|(_, character)| character.online)
            .map(|(serial, _)| serial)
            .collect();
        for &mobile in &online {
            info!(%mobile, "logging out a character");
            let _ = self.apply_command(GameCommand::LogOut { mobile });
        }
        online.len()
    }

    /// Makes the characters of the seed accounts that are missing (an account's character of
    /// that name), offline at the spawn point, through logged `CreateCharacter` commands. A
    /// name another account's character has, or a full account, is skipped with a warning.
    pub(crate) fn seed_characters(&mut self, seeds: &[(u64, Vec<String>)]) {
        for (account, names) in seeds {
            for name in names {
                let name = appearance::tidy_name(name);
                let mine = self
                    .world
                    .characters_of(*account)
                    .into_iter()
                    .any(|(_, serial)| {
                        self.world
                            .mobile_snapshot(serial)
                            .is_ok_and(|mobile| mobile.name.eq_ignore_ascii_case(&name))
                    });
                if mine {
                    continue;
                }
                if let Some(popup) = appearance::name_refusal(&name).or_else(|| {
                    self.name_taken(&name)
                        .then_some(LoginPopup::CharacterExists)
                }) {
                    warn!(account, %name, ?popup, "seed character not made");
                    continue;
                }
                let used: BTreeSet<u8> = self
                    .world
                    .characters_of(*account)
                    .into_iter()
                    .map(|(slot, _)| slot)
                    .collect();
                let Some(slot) = (0..CHARACTER_SLOTS).find(|slot| !used.contains(slot)) else {
                    warn!(account, %name, "seed character not made: every slot is taken");
                    continue;
                };
                let request = CharacterCreation {
                    name: name.clone(),
                    strength: 45,
                    dexterity: 35,
                    intelligence: 10,
                    skin_hue: 1020,
                    hair_graphic: 0x203B,
                    hair_hue: 1120,
                    shirt_hue: 0x0030,
                    pants_hue: 0x0040,
                    ..CharacterCreation::default()
                };
                let look = appearance::settle_look(&request);
                match self.apply_command(GameCommand::CreateCharacter {
                    account: *account,
                    slot,
                    name: name.clone(),
                    look: Some(look),
                }) {
                    Ok(_) => info!(account, slot, %name, "seed character made"),
                    Err(rejection) => warn!(account, %name, ?rejection, "seed character not made"),
                }
            }
        }
    }

    pub(crate) async fn handle_game_server_login(
        &mut self,
        session: SessionId,
        auth_id: u32,
        username: String,
        password: String,
        net_client_version: ClientVersion,
    ) {
        if self.has_logged_in(session) {
            warn!(?session, "rejected a second game login on one connection");
            self.disconnect(session, "second login").await;
            return;
        }
        self.forget_expired_auth();
        let resolved = if let Some(pending) = self.pending_auth.remove(&auth_id) {
            if self.db.is_some() && !relay_matches(&pending, &username, &password) {
                warn!(
                    ?session,
                    "rejected 0x91: account or password differs from the 0x80 login"
                );
                self.reject_login(session, LoginRejectReason::BadPassword, "relay mismatch")
                    .await;
                return;
            }
            let final_user = if !pending.username.trim().is_empty() {
                Some(pending.username)
            } else if !username.trim().is_empty() {
                Some(username.trim().to_string())
            } else {
                None
            };
            final_user
                .filter(|_| self.db.is_none() || pending.account.is_some())
                .map(|user| (user, pending.client_version, pending.account))
        } else if self.config.dev_accept_any_auth && auth_id != 0 {
            let trimmed = username.trim();
            if trimmed.is_empty() {
                None
            } else if self.db.is_some() {
                // No `0x80` checked a password on this path, so this login does.
                self.sessions.entry(session).or_default().username = trimmed.to_string();
                self.begin_password_check(
                    session,
                    trimmed.to_string(),
                    password,
                    AfterCheck::GameLogin {
                        client_version: net_client_version,
                    },
                )
                .await;
                return;
            } else {
                Some((trimmed.to_string(), net_client_version, None))
            }
        } else {
            None
        };

        if self.db.is_some() && resolved.is_some() {
            // The relay matched the `0x80` password; deleting a character asks for it again.
            self.sessions.entry(session).or_default().login_digest =
                Some(password_digest(&password));
        }
        let Some((account_name, version, account)) = resolved else {
            warn!(
                ?session,
                auth_id = format_args!("0x{auth_id:08X}"),
                "rejected invalid 0x91 auth_id"
            );
            self.reject_login(session, LoginRejectReason::BadComm, "invalid auth_id")
                .await;
            return;
        };

        self.finish_game_login(session, account_name, version, account)
            .await;
    }

    /// Answers a `0x80` login with the server list (`0xA8`).
    pub(crate) async fn send_server_list(&mut self, session: SessionId) {
        let server_list = ServerPacket::ServerList {
            flags: 0x5D,
            servers: vec![ShardEntry {
                index: 0,
                name: self.config.shard_name.clone(),
                full_percent: 0,
                time_zone: 0,
                address: self.advertise_ip,
            }],
        };
        self.send_packet(session, server_list).await;
    }

    /// Rejects a login with `reason` (`0x82`) and closes the session.
    pub(crate) async fn reject_login(
        &mut self,
        session: SessionId,
        reason: LoginRejectReason,
        why: &'static str,
    ) {
        self.send_packet(session, ServerPacket::AccountLoginRejected { reason })
            .await;
        self.disconnect(session, why).await;
    }

    /// Looks `username` up and starts the password work its login needs, off the loop
    /// (RFC-0012). The result comes back as a [`PasswordCheck`]; see
    /// [`ShardState::handle_password_check`]. Needs a database.
    /// Whether `session` already logged in to an account or the game: a connection logs in
    /// once (RFC-0012).
    pub(crate) fn has_logged_in(&self, session: SessionId) -> bool {
        self.sessions
            .get(&session)
            .is_some_and(|s| s.account.is_some() || s.authenticated)
            || self.session_to_serial.contains_key(&session)
    }

    pub(crate) async fn begin_password_check(
        &mut self,
        session: SessionId,
        username: String,
        password: String,
        after: AfterCheck,
    ) {
        let Some(db) = self.db.as_ref() else {
            return;
        };
        if self.has_logged_in(session) {
            warn!(?session, "rejected a second login on one connection");
            self.disconnect(session, "second login").await;
            return;
        }
        if self
            .sessions
            .get(&session)
            .is_some_and(|s| s.checking_password)
        {
            debug!(
                ?session,
                "ignored a second login while a password check runs"
            );
            return;
        }
        let address = self.sessions.get(&session).and_then(|s| s.peer);
        let now = std::time::Instant::now();
        match self.login_guard.admit(&username, address, now) {
            Ok(()) => {}
            Err(Refusal::Busy) => {
                info!(?session, %username, "rejected login: too many password checks running");
                self.reject_login(session, LoginRejectReason::BadComm, "login busy")
                    .await;
                return;
            }
            Err(Refusal::TooManyFailures) => {
                info!(?session, %username, "rejected login: too many wrong passwords");
                self.reject_login(session, LoginRejectReason::Blocked, "too many failures")
                    .await;
                return;
            }
        }
        let request = match db.find_account(&username) {
            Ok(Some(account)) => {
                if account_id(&account).is_some_and(|id| self.online_accounts.contains_key(&id)) {
                    info!(?session, %username, "rejected login: account already in the world");
                    self.reject_login(session, LoginRejectReason::InUse, "account in use")
                        .await;
                    return;
                }
                match account.password_hash {
                    Some(hash) => CheckRequest::Verify { hash },
                    None => CheckRequest::SetPassword,
                }
            }
            Ok(None) if self.config.auto_create_accounts => {
                if let Some(problem) = credential_problem(&username) {
                    info!(?session, %username, problem, "rejected new account name");
                    self.reject_login(session, LoginRejectReason::Invalid, "bad account name")
                        .await;
                    return;
                }
                if !self.login_guard.may_create(address, now) {
                    info!(?session, %username, "rejected login: address created enough accounts");
                    self.reject_login(session, LoginRejectReason::Blocked, "too many accounts")
                        .await;
                    return;
                }
                CheckRequest::Create
            }
            Ok(None) => {
                info!(?session, %username, "rejected login: no such account");
                self.reject_login(session, LoginRejectReason::Invalid, "no such account")
                    .await;
                return;
            }
            Err(err) => {
                error!(?session, %username, %err, "account lookup failed");
                self.reject_login(session, LoginRejectReason::BadComm, "account lookup failed")
                    .await;
                return;
            }
        };
        if password.is_empty() && !matches!(request, CheckRequest::Verify { .. }) {
            info!(?session, %username, "rejected login: a new password cannot be empty");
            self.reject_login(session, LoginRejectReason::Invalid, "empty password")
                .await;
            return;
        }
        let state = self.sessions.entry(session).or_default();
        state.checking_password = true;
        state.login_digest = Some(password_digest(&password));
        self.login_guard.started(address);
        accounts::spawn_check(
            self.checks_tx.clone(),
            session,
            address,
            username,
            password,
            after,
            request,
        );
    }

    /// Applies a finished password check: records the login (creating the account or setting
    /// its first password if that is what the check was for), then carries the login on.
    pub(crate) async fn handle_password_check(&mut self, check: PasswordCheck) {
        let PasswordCheck {
            session,
            address,
            username,
            after,
            outcome,
        } = check;
        self.login_guard.finished(address);
        let now = std::time::Instant::now();
        match &outcome {
            CheckOutcome::WrongPassword => self.login_guard.failed(&username, address, now),
            CheckOutcome::Verified | CheckOutcome::NewPassword(_) => {
                self.login_guard.succeeded(&username);
            }
            CheckOutcome::NewAccount(_) | CheckOutcome::Failed(_) => {}
        }
        let Some(state) = self.sessions.get_mut(&session) else {
            return; // the client left meanwhile
        };
        state.checking_password = false;
        let Some(db) = self.db.as_ref() else {
            return;
        };
        let recorded = match outcome {
            CheckOutcome::Verified => db.record_login(&username).map(Some),
            CheckOutcome::NewPassword(hash) => match db.find_account(&username) {
                // Only this loop writes accounts, so the row is as the check saw it unless the
                // account changed in between; then the login starts over.
                Ok(Some(account)) if account.password_hash.is_none() => db
                    .set_password_hash(&username, &hash)
                    .and_then(|_| db.record_login(&username))
                    .map(Some),
                Ok(_) => Ok(None),
                Err(err) => Err(err),
            },
            CheckOutcome::NewAccount(hash) => match db.create_account(&username, &hash) {
                Ok(Some(_)) => {
                    info!(?session, %username, "created account on first login");
                    self.login_guard.created(address, now);
                    db.record_login(&username).map(Some)
                }
                other => other,
            },
            CheckOutcome::WrongPassword => {
                info!(?session, %username, "rejected login: wrong password");
                self.reject_login(session, LoginRejectReason::BadPassword, "wrong password")
                    .await;
                return;
            }
            CheckOutcome::Failed(err) => {
                error!(?session, %username, %err, "password hashing failed");
                self.reject_login(session, LoginRejectReason::BadComm, "password check failed")
                    .await;
                return;
            }
        };
        let account = match recorded {
            Ok(Some(account)) => account,
            Ok(None) => {
                info!(?session, %username, "rejected login: account changed during the check");
                self.reject_login(session, LoginRejectReason::Invalid, "account changed")
                    .await;
                return;
            }
            Err(err) => {
                error!(?session, %username, %err, "recording the login failed");
                self.reject_login(session, LoginRejectReason::BadComm, "account update failed")
                    .await;
                return;
            }
        };
        let Some(id) = account_id(&account) else {
            error!(?session, %username, id = account.id, "account id out of range");
            self.reject_login(session, LoginRejectReason::BadComm, "bad account id")
                .await;
            return;
        };
        if let Some(state) = self.sessions.get_mut(&session) {
            state.account = Some(id);
        }
        match after {
            AfterCheck::ServerList => self.send_server_list(session).await,
            AfterCheck::GameLogin { client_version } => {
                self.finish_game_login(session, username, client_version, Some(id))
                    .await;
            }
        }
    }

    /// The one place the creation screen offers, which is where every character is born.
    fn birthplace(&self) -> CityEntry {
        let (facet, location) = self.config.spawn;
        CityEntry {
            city: "Dimensional Plaza".to_string(),
            building: "Rafdonia".to_string(),
            location,
            facet,
            description_cliloc: EMPTY_CLILOC,
        }
    }

    /// Accepts a game login (`0x91`): sends the features and the character list. With an
    /// account, the session becomes the account's one session in the world.
    pub(crate) async fn finish_game_login(
        &mut self,
        session: SessionId,
        account_name: String,
        version: ClientVersion,
        account: Option<u64>,
    ) {
        if let Some(id) = account {
            if self
                .online_accounts
                .get(&id)
                .is_some_and(|&other| other != session)
            {
                info!(?session, account = %account_name, "rejected game login: account in use");
                self.reject_login(session, LoginRejectReason::InUse, "account in use")
                    .await;
                return;
            }
            self.online_accounts.insert(id, session);
        }

        debug!(?session, account = %account_name, %version, "0x91 game server login accepted");
        let state = self.sessions.entry(session).or_default();
        state.username = account_name.clone();
        state.client_version = version;
        state.authenticated = true;
        state.account = account;

        self.send_packet(
            session,
            ServerPacket::SupportedFeatures {
                flags: SUPPORTED_FEATURES_FLAGS,
                extended: true,
            },
        )
        .await;

        let cities = vec![self.birthplace()];

        // A guest has one slot named after the login; an account lists its characters by slot,
        // and an empty list sends the client to the creation screen (RFC-0013).
        let characters = match account {
            Some(id) => self.character_slots(id),
            None => vec![CharacterSlot { name: account_name }],
        };

        self.send_packet(
            session,
            ServerPacket::CharacterList {
                characters,
                cities,
                flags: CHARACTER_LIST_FLAGS,
                new_format: true,
            },
        )
        .await;

        self.send_packet(session, ServerPacket::ClientVersionRequest)
            .await;

        // The shard client may have announced its bits while the password was checked.
        self.answer_capabilities(session).await;
    }

    /// Records the client's capability bits (RFC-0017 §3). The first announcement on a
    /// connection counts. The answer goes out now when the game login is already accepted,
    /// and otherwise from [`Self::finish_game_login`]. Session plumbing, not a command.
    pub(crate) async fn handle_capabilities(
        &mut self,
        session: SessionId,
        announced: Capabilities,
    ) {
        let state = self.sessions.entry(session).or_default();
        if state.announced_capabilities.is_some() {
            debug!(?session, %announced, "repeated capability announcement ignored");
            return;
        }
        state.announced_capabilities = Some(announced);
        if state.authenticated {
            self.answer_capabilities(session).await;
        }
    }

    /// Answers an announcement with the bits this shard uses, once per connection, and logs
    /// the set. Does nothing for a client that announced nothing (a vanilla client).
    pub(crate) async fn answer_capabilities(&mut self, session: SessionId) {
        let Some(state) = self.sessions.get_mut(&session) else {
            return;
        };
        let Some(announced) = state.announced_capabilities else {
            return;
        };
        if state.capabilities_answered {
            return;
        }
        let accepted = announced.intersection(SHARD_CAPABILITIES);
        state.capabilities = accepted;
        state.capabilities_answered = true;
        let in_grey = state.grey;
        info!(?session, account = %state.username, %announced, %accepted, "capabilities");
        self.send_packet(session, ServerPacket::CapabilitiesAccepted { accepted })
            .await;
        // The client ignores the grey until it has this answer, so one that announced its bits
        // only once in the world hears where it already stands now.
        if in_grey {
            self.tell_miasma(session).await;
        }
        self.tell_field_of_view(session).await;
        if accepted.contains(Capabilities::BIM_STRUCTURES) {
            self.send_structures_for_session(session).await;
        }
    }

    pub(crate) async fn handle_login_character(
        &mut self,
        session: SessionId,
        requested_name: String,
        slot: u32,
    ) {
        let account = self.sessions.get(&session).and_then(|s| s.account);
        let Some(id) = account else {
            // A guest's mobile is made on each login and named as asked.
            if let Some(prev_serial) = self.session_to_serial.remove(&session) {
                self.serial_to_session.remove(&prev_serial);
                self.leave(account, prev_serial).await;
            }
            let name = if requested_name.trim().is_empty() {
                self.guest_name(session)
            } else {
                requested_name
            };
            let entered = self.apply_command(GameCommand::EnterWorld { name });
            if let Ok(Some(mobile)) = entered {
                self.give_starter_horse(mobile).await;
            }
            self.enter_world(session, entered, slot).await;
            return;
        };
        if self.session_to_serial.contains_key(&session) {
            warn!(
                ?session,
                "ignored 0x5D: a character is already in the world"
            );
            return;
        }
        let character = self
            .world
            .characters_of(id)
            .into_iter()
            .find(|&(s, _)| u32::from(s) == slot)
            .map(|(_, serial)| serial);
        let Some(mobile) = character else {
            info!(?session, slot, "0x5D names an empty slot");
            self.send_packet(
                session,
                ServerPacket::PopupMessage {
                    popup: LoginPopup::CharacterNotFound,
                },
            )
            .await;
            return;
        };
        let entered = self
            .apply_command(GameCommand::LogIn { mobile })
            .map(|_| Some(mobile));
        self.enter_world(session, entered, slot).await;
    }

    /// Answers a creation request (`0x00`/`0xF8`): makes the character in the first empty slot
    /// and brings it into the world (RFC-0013).
    pub(crate) async fn handle_create_character(
        &mut self,
        session: SessionId,
        request: CharacterCreation,
    ) {
        if self.too_many_refused_character_requests(session) {
            return;
        }
        if self.session_to_serial.contains_key(&session) {
            warn!(?session, "ignored character creation: already in the world");
            return;
        }
        let state = self.sessions.get(&session);
        let account = state.and_then(|s| s.account);
        let name = appearance::tidy_name(&request.name);

        let Some(id) = account else {
            let name = if name.is_empty() {
                self.guest_name(session)
            } else {
                name
            };
            let entered = self.apply_command(GameCommand::EnterWorld { name });
            if let Ok(Some(mobile)) = entered {
                self.give_starter_horse(mobile).await;
            }
            self.enter_world(session, entered, 0).await;
            return;
        };

        let refusal = appearance::name_refusal(&name).or_else(|| {
            self.name_taken(&name)
                .then_some(LoginPopup::CharacterExists)
        });
        if let Some(popup) = refusal {
            info!(?session, %name, ?popup, "refused a character name");
            self.send_packet(session, ServerPacket::PopupMessage { popup })
                .await;
            self.note_refused_character_request(session).await;
            return;
        }
        let used: BTreeSet<u8> = self
            .world
            .characters_of(id)
            .into_iter()
            .map(|(slot, _)| slot)
            .collect();
        let Some(slot) = (0..CHARACTER_SLOTS).find(|slot| !used.contains(slot)) else {
            warn!(?session, "character creation with every slot taken");
            self.disconnect(session, "no free character slot").await;
            return;
        };

        let look = appearance::settle_look(&request);
        let healer = look
            .skills
            .iter()
            .any(|&(skill, base)| skill == healing::HEALING && base > 0);
        let skills = look.skills.clone();
        let entered = self
            .apply_command(GameCommand::CreateCharacter {
                account: id,
                slot,
                name,
                look: Some(look),
            })
            .and_then(|created| match created {
                Some(mobile) => {
                    if healer {
                        self.give_starter_bandages(mobile);
                    }
                    self.give_starter_tools(mobile, &skills);
                    self.apply_command(GameCommand::LogIn { mobile })
                        .map(|_| Some(mobile))
                }
                None => Ok(None),
            });
        if let Ok(Some(mobile)) = entered {
            self.give_starter_horse(mobile).await;
        }
        self.enter_world(session, entered, u32::from(slot)).await;
    }

    /// Answers a delete request (`0x83`): an offline character of the account goes, with what
    /// it wears; the client always gets the updated list (`0x86`), after the refusal (`0x85`)
    /// if there is one.
    pub(crate) async fn handle_delete_character(
        &mut self,
        session: SessionId,
        password: &str,
        index: u32,
    ) {
        if self.too_many_refused_character_requests(session) {
            return;
        }
        let state = self.sessions.get(&session);
        let Some(id) = state.and_then(|s| s.account) else {
            self.send_packet(
                session,
                ServerPacket::CharacterDeleteRefused {
                    reason: DeleteCharacterRefusal::BadRequest,
                },
            )
            .await;
            return;
        };
        // ClassicUO sends the password field blank; the session already proved the password
        // at login and is the account's only one in the game, so a blank field is accepted.
        // A password that is typed must still be the account's.
        let password_ok = password.is_empty()
            || state
                .and_then(|s| s.login_digest)
                .is_some_and(|digest| digests_match(&digest, &password_digest(password)));
        let character = self
            .world
            .characters_of(id)
            .into_iter()
            .find(|&(slot, _)| u32::from(slot) == index)
            .map(|(_, serial)| serial);
        let refusal = match character {
            _ if !password_ok => Some(DeleteCharacterRefusal::PasswordInvalid),
            None => Some(DeleteCharacterRefusal::CharacterNotFound),
            Some(mobile) if self.serial_to_session.contains_key(&mobile) => {
                Some(DeleteCharacterRefusal::BeingPlayed)
            }
            Some(mobile) => match self.apply_command(GameCommand::DeleteCharacter { mobile }) {
                Ok(_) => {
                    info!(?session, %mobile, slot = index, "character deleted");
                    None
                }
                Err(_) => Some(DeleteCharacterRefusal::BadRequest),
            },
        };
        if let Some(reason) = refusal {
            info!(
                ?session,
                slot = index,
                ?reason,
                "refused a character deletion"
            );
            self.send_packet(session, ServerPacket::CharacterDeleteRefused { reason })
                .await;
        }
        let characters = self.character_slots(id);
        self.send_packet(session, ServerPacket::CharacterListUpdate { characters })
            .await;
        if refusal.is_some() {
            self.note_refused_character_request(session).await;
        }
    }

    /// Whether this connection already used up its refused character requests; it is being
    /// closed, so its queued packets cost no more world scans.
    pub(crate) fn too_many_refused_character_requests(&self, session: SessionId) -> bool {
        self.sessions
            .get(&session)
            .is_some_and(|s| s.refused_character_requests >= MAX_REFUSED_CHARACTER_REQUESTS)
    }

    /// Counts a refused creation or deletion and closes the connection at the limit, so one
    /// connection cannot keep the loop scanning every character.
    pub(crate) async fn note_refused_character_request(&mut self, session: SessionId) {
        let state = self.sessions.entry(session).or_default();
        state.refused_character_requests = state.refused_character_requests.saturating_add(1);
        if state.refused_character_requests >= MAX_REFUSED_CHARACTER_REQUESTS {
            warn!(?session, "too many refused character requests");
            self.disconnect(session, "too many refused character requests")
                .await;
        }
    }

    /// The account's characters by slot, for `0xA9` and `0x86`; an empty name is a free slot.
    pub(crate) fn character_slots(&self, account: u64) -> Vec<CharacterSlot> {
        let mut slots = vec![CharacterSlot::default(); usize::from(CHARACTER_SLOTS)];
        for (slot, serial) in self.world.characters_of(account) {
            if let (Some(entry), Ok(snapshot)) = (
                slots.get_mut(usize::from(slot)),
                self.world.mobile_snapshot(serial),
            ) {
                entry.name = snapshot.name;
            }
        }
        slots
    }

    /// Whether some character on the shard already has `name`, ignoring case.
    pub(crate) fn name_taken(&self, name: &str) -> bool {
        self.world.characters().into_iter().any(|(serial, _)| {
            self.world
                .mobile_snapshot(serial)
                .is_ok_and(|snapshot| snapshot.name.eq_ignore_ascii_case(name))
        })
    }

    /// The name a guest gets when it asks for none: its login, or "Adventurer".
    pub(crate) fn guest_name(&self, session: SessionId) -> String {
        self.sessions
            .get(&session)
            .map(|s| s.username.clone())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Adventurer".to_string())
    }

    /// Whether a session may pick, make or delete characters: it played the `0x91` that holds
    /// its account, or, without a database, it is a guest.
    pub(crate) fn plays_account_or_guest(&self, session: SessionId) -> bool {
        if self.db.is_none() {
            return true;
        }
        let account = self.sessions.get(&session).and_then(|s| s.account);
        account.is_some_and(|id| self.online_accounts.get(&id) == Some(&session))
    }

    /// Where `mobile` stands, when nothing there holds it up.
    pub(crate) fn over_nothing(&self, mobile: Serial) -> Option<(Facet, Point3D)> {
        let terrain = self.config.terrain.as_deref()?;
        let place = self.world.mobile_snapshot(mobile).ok()?;
        let (facet, at) = (place.facet, place.pos);
        let ground = terrain.walk_height(facet, at.x, at.y, at.z);
        (!matches!(ground, Ok(Some(_)))).then_some((facet, at))
    }

    /// Puts `mobile` where characters are born when it has nothing to stand on: its world was
    /// saved on other land, as another seed makes it. It could not take a step from there. The
    /// pets that follow it go along, and so does any other that has nothing to stand on.
    async fn find_ground(&mut self, mobile: Serial) {
        if let Some(from) = self.over_nothing(mobile) {
            let (facet, to) = rules(&self.config, self.tick).spawn_point();
            warn!(%mobile, ?from, ?to, "no ground under a character; it starts anew");
            let go = GameCommand::Teleport { mobile, facet, to };
            if let Err(err) = self.apply_command(go) {
                warn!(%mobile, ?err, "could not move a character to where there is ground");
                return;
            }
            self.bring_pets(mobile, from).await;
        }
        self.pull_out_pets(mobile).await;
    }

    /// Sends the packets that put a mobile that just came into the world on the client's
    /// screen, or disconnects if bringing it in failed.
    pub(crate) async fn enter_world(
        &mut self,
        session: SessionId,
        entered: Result<Option<Serial>, CommandRejection>,
        slot: u32,
    ) {
        let serial = match entered {
            Ok(Some(serial)) => serial,
            Ok(None) | Err(_) => {
                error!(?session, "failed to spawn player mobile");
                self.disconnect(session, "failed to spawn player").await;
                return;
            }
        };

        self.session_to_serial.insert(session, serial);
        self.serial_to_session.insert(serial, session);
        // Before the snapshot below, so the worn items sent to the client include it.
        self.ensure_backpack(serial);
        self.enlist_explorer(serial);
        self.settle_size(serial);
        self.find_ground(serial).await;

        let snapshot = match self.world.mobile_snapshot(serial) {
            Ok(snap) => snap,
            Err(err) => {
                error!(?session, %serial, %err, "failed to snapshot spawned player");
                return;
            }
        };

        let (map_width, map_height) = snapshot.facet.dimensions();
        info!(
            ?session,
            %serial,
            name = %snapshot.name,
            slot,
            pos = ?snapshot.pos,
            "player entered world"
        );

        self.start_live_map(session).await;
        self.send_packet(
            session,
            ServerPacket::LoginConfirm {
                serial: snapshot.serial,
                body: snapshot.body,
                pos: snapshot.pos,
                direction: snapshot.direction,
                map_width,
                map_height,
            },
        )
        .await;

        self.send_packet(
            session,
            ServerPacket::MapChange {
                facet: snapshot.facet,
            },
        )
        .await;
        self.send_packet(
            session,
            ServerPacket::Season {
                season: self.config.sky.season.id(),
                play_sound: true,
            },
        )
        .await;

        self.send_draw_game_player(session, &snapshot).await;
        // Whoever left in war mode is still in it, and a client starts at peace.
        if snapshot.war_mode {
            self.send_packet(session, ServerPacket::WarModeAck { war_mode: true })
                .await;
        }
        for worn in self.world.worn_items(serial).unwrap_or_default() {
            self.send_packet(
                session,
                ServerPacket::WornItem {
                    serial: worn.serial,
                    graphic: worn.graphic,
                    layer: worn.layer,
                    mobile: serial,
                    hue: worn.hue,
                },
            )
            .await;
        }
        // What it carries lights it on the Labyrinth's floors only (RFC-0033 §7).
        let personal = personal_light(snapshot.facet);
        self.send_personal_light(session, serial, personal).await;
        // A client entering the world (again) has no light or weather yet. `grey` stays:
        // it is what the client was last told of the miasma (RFC-0033 §1).
        if let Some(state) = self.sessions.get_mut(&session) {
            state.light = None;
            state.personal_light = personal;
            state.weather = None;
        }
        self.send_light(session, &snapshot).await;
        self.send_weather(session, &snapshot).await;

        // Everyone already in view appears to the newcomer, and the newcomer to them (RFC-0014).
        let nearby = self.others_in_view(&snapshot);
        for &other in &nearby {
            self.send_mobile_incoming(session, other).await;
        }
        // And what lies on the ground around it (RFC-0021).
        self.filling.blank(session);
        self.refresh_items_in_view(session, &BTreeSet::new(), &snapshot)
            .await;

        self.send_packet(session, ServerPacket::LoginComplete).await;

        self.send_packet(
            session,
            ServerPacket::UnicodeMessage {
                serial: Serial::MINUS_ONE,
                graphic: 0xFFFF,
                msg_type: 0x00,
                hue: 0x0035,
                font: 3,
                lang: "ENU".to_string(),
                name: "System".to_string(),
                text: format!("Welcome to {}, {}!", self.config.shard_name, snapshot.name),
            },
        )
        .await;

        self.tell_the_hour(serial, snapshot.facet).await;
        self.go_on_resting(serial).await;

        for other in nearby {
            if let Some(&other_session) = self.serial_to_session.get(&other) {
                self.send_mobile_incoming(other_session, serial).await;
            }
        }
        self.startle_near(serial);
    }

    pub(crate) async fn handle_disconnect(&mut self, session: SessionId) {
        if let Some(&serial) = self.session_to_serial.get(&session) {
            self.cancel_trade_of(serial).await;
            self.leave_party_for_good(serial).await;
        }
        self.targets.remove(&session);
        self.crafting.forget(session);
        self.filling.forget(session);
        self.live_land.forget(session);
        let account = self.sessions.remove(&session).and_then(|s| s.account);
        if let Some(id) = account
            && self.online_accounts.get(&id) == Some(&session)
        {
            self.online_accounts.remove(&id);
        }
        let Some(serial) = self.session_to_serial.remove(&session) else {
            return;
        };
        self.serial_to_session.remove(&serial);
        self.leave(account, serial).await;
    }

    /// `serial` goes with its session: out of the others' view, then logged out when it is an
    /// account's character, which stays in the world as it is, or removed with all it wears
    /// when it is a guest's. A guest first gets off its mount, shown to those around, so the
    /// mount stays behind in view. What it held on its cursor goes back, for all to see.
    pub(crate) async fn leave(&mut self, account: Option<u64>, serial: Serial) {
        if account.is_none() {
            self.try_dismount(serial).await;
        }
        self.remove_from_others_view(serial).await;
        let held = self.world.held_item(serial);
        let _ = self.apply_command(leave_command(account, serial));
        if let Some(item) = held
            // What it put back on is as unseen as itself.
            && !matches!(self.where_is(item), Some(Place::Worn(_)))
        {
            self.show_put_back(item, None).await;
        }
    }
}

/// An account's id as the world stores it. Ids are SQLite rowids, so never negative.
pub(crate) fn account_id(account: &uo_db::Account) -> Option<u64> {
    u64::try_from(account.id).ok()
}

/// How a session's mobile leaves: an account's character is logged out and stays in the world;
/// a guest's mobile is removed.
pub(crate) fn leave_command(account: Option<u64>, mobile: Serial) -> GameCommand {
    if account.is_some() {
        GameCommand::LogOut { mobile }
    } else {
        GameCommand::LeaveWorld { mobile }
    }
}

/// Whether a relayed `0x91` is the same account and password as the `0x80` that earned the
/// relay. With a database the relay alone is not enough to log in (RFC-0012).
pub(crate) fn relay_matches(pending: &PendingAuth, username: &str, password: &str) -> bool {
    pending.username == username.trim()
        && pending
            .digest
            .is_some_and(|d| digests_match(&d, &password_digest(password)))
}

/// Validates a relay `auth_id` against UO wire seed collisions (RFC-0002 / RFC-0005):
/// - `0x0000_0000` is rejected as a null seed.
/// - `0xFFFF_FFFF` collides with UO:KR 4-byte seeds (`0xE3`).
/// - `0xEFxx_xxxx` collides with 21-byte `0xEF` SeedExtended on shared login/game ports.
pub(crate) const fn is_valid_auth_id(candidate: u32) -> bool {
    candidate != 0 && candidate != u32::MAX && (candidate >> 24) != 0xEF
}

pub(crate) fn advertise_ipv4_for(addr: SocketAddr) -> Ipv4Addr {
    match addr.ip() {
        IpAddr::V4(v4) if !v4.is_unspecified() => v4,
        _ => Ipv4Addr::LOCALHOST,
    }
}
