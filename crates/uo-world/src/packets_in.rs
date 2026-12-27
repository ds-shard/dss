//! Packets in: every network event and client packet, routed to the system that
//! handles it. A new packet adds one arm here and its handler in its system's module.

use tokio::time::Instant;
use tracing::{debug, warn};
use uo_net::{NetEvent, SessionId};
use uo_protocol::{ClientPacket, LoginRejectReason, ServerPacket};
use uo_types::ClientVersion;

use crate::accounts::AfterCheck;
use crate::state::{PendingAuth, SessionState, ShardState};
use crate::{crafting, law, words};

impl ShardState {
    pub(crate) async fn handle_event(&mut self, event: NetEvent) {
        match event {
            NetEvent::Connected { session, peer } => {
                debug!(?session, %peer, "shard registered session");
                self.sessions.insert(
                    session,
                    SessionState {
                        peer: Some(peer.ip()),
                        ..SessionState::default()
                    },
                );
            }
            NetEvent::Packet {
                session,
                client_version,
                packet,
            } => {
                self.handle_packet(session, client_version, packet).await;
            }
            NetEvent::Disconnected { session, reason } => {
                debug!(?session, %reason, "shard handling session disconnect");
                self.handle_disconnect(session).await;
            }
        }
    }

    pub(crate) async fn handle_packet(
        &mut self,
        session: SessionId,
        net_client_version: ClientVersion,
        packet: ClientPacket,
    ) {
        if self.refuse_deed(session, &packet).await {
            return;
        }
        match packet {
            ClientPacket::SeedExtended { seed, version } => {
                debug!(?session, seed = format_args!("0x{seed:08X}"), %version, "0xEF seed received");
                let state = self.sessions.entry(session).or_default();
                state.client_version = version;
            }
            ClientPacket::AccountLogin {
                username,
                password,
                next_login_key: _,
            } => {
                let effective_user = username.trim().to_string();
                if effective_user.is_empty() {
                    warn!(
                        ?session,
                        "rejected 0x80 account login with empty username (ClassicUO requires non-empty Account)"
                    );
                    self.send_packet(
                        session,
                        ServerPacket::AccountLoginRejected {
                            reason: LoginRejectReason::Invalid,
                        },
                    )
                    .await;
                    self.disconnect(session, "empty username").await;
                    return;
                }
                debug!(?session, username = %effective_user, "0x80 account login");
                if self.has_logged_in(session) {
                    warn!(?session, "rejected a second login on one connection");
                    self.disconnect(session, "second login").await;
                    return;
                }
                let state = self.sessions.entry(session).or_default();
                state.username = effective_user.clone();

                if self.db.is_some() {
                    self.begin_password_check(
                        session,
                        effective_user,
                        password,
                        AfterCheck::ServerList,
                    )
                    .await;
                } else {
                    self.send_server_list(session).await;
                }
            }
            ClientPacket::SelectServer { shard_index } => {
                debug!(?session, shard_index, "0xA0 select server");
                let (username, client_version, account, digest) = self
                    .sessions
                    .get(&session)
                    .map(|s| {
                        (
                            s.username.clone(),
                            s.client_version,
                            s.account,
                            s.login_digest,
                        )
                    })
                    .unwrap_or_else(|| ("Adventurer".to_string(), net_client_version, None, None));
                if self.db.is_some() && account.is_none() {
                    warn!(?session, "rejected 0xA0 before the account login passed");
                    self.reject_login(session, LoginRejectReason::Invalid, "no account login")
                        .await;
                    return;
                }

                let auth_id = self.next_auth_id();
                self.pending_auth.insert(
                    auth_id,
                    PendingAuth {
                        username,
                        client_version,
                        account,
                        digest,
                        issued: Instant::now(),
                    },
                );

                self.send_packet(
                    session,
                    ServerPacket::PlayServerRelay {
                        address: self.advertise_ip,
                        port: self.local_addr.port(),
                        auth_id,
                    },
                )
                .await;
            }
            ClientPacket::GameServerLogin {
                auth_id,
                username,
                password,
            } => {
                self.handle_game_server_login(
                    session,
                    auth_id,
                    username,
                    password,
                    net_client_version,
                )
                .await;
            }
            ClientPacket::ClientVersionReport { version } => {
                if let Ok(parsed) = version.parse::<ClientVersion>() {
                    debug!(?session, %parsed, "0xBD client version updated");
                    let state = self.sessions.entry(session).or_default();
                    state.client_version = parsed;
                }
            }
            ClientPacket::LoginCharacter {
                name,
                client_flags: _,
                slot,
                client_ip: _,
            } => {
                if !self.plays_account_or_guest(session) {
                    warn!(
                        ?session,
                        "rejected 0x5D before a game login for the account"
                    );
                    self.disconnect(session, "no account login").await;
                    return;
                }
                self.handle_login_character(session, name, slot).await;
            }
            ClientPacket::CreateCharacter(request) => {
                if !self.plays_account_or_guest(session) {
                    warn!(?session, "rejected character creation before a game login");
                    self.disconnect(session, "no account login").await;
                    return;
                }
                self.handle_create_character(session, request).await;
            }
            ClientPacket::DeleteCharacter {
                password,
                index,
                client_ip: _,
            } => {
                if !self.plays_account_or_guest(session) {
                    warn!(?session, "rejected character deletion before a game login");
                    self.disconnect(session, "no account login").await;
                    return;
                }
                self.handle_delete_character(session, &password, index)
                    .await;
            }
            ClientPacket::Ping { sequence } => {
                self.send_packet(session, ServerPacket::PingAck { sequence })
                    .await;
            }
            ClientPacket::MoveRequest {
                direction,
                running,
                sequence,
                fastwalk_key: _,
            } => {
                self.handle_move_request(session, direction, running, sequence)
                    .await;
            }
            ClientPacket::ResyncRequest => {
                self.handle_resync_request(session).await;
            }
            ClientPacket::WarModeRequest { war_mode } => {
                self.handle_war_mode(session, war_mode).await;
            }
            ClientPacket::AttackRequest { serial } => {
                self.handle_attack_request(session, serial).await;
            }
            ClientPacket::RenameRequest(asked) => self.handle_rename(session, asked).await,
            ClientPacket::StatusRequest { request, serial } => {
                self.handle_status_request(session, request, serial).await;
            }
            packet @ ClientPacket::TextCommand { .. } => {
                if let Some(skill) = packet.used_skill() {
                    self.handle_use_skill(session, skill).await;
                } else if packet.opens_door() {
                    self.open_the_door_ahead(session).await;
                } else {
                    debug!(?session, ?packet, "0x12 text command ignored");
                }
            }
            ClientPacket::SkillLockRequest { skill, lock } => {
                self.handle_skill_lock(session, skill, lock).await;
            }
            ClientPacket::StatLockRequest { stat, lock } => {
                self.handle_stat_lock(session, stat, lock).await;
            }
            ClientPacket::PropertiesRequest(asked) => {
                self.handle_properties_request(session, asked).await;
            }
            ClientPacket::SingleClick { serial } => {
                self.handle_single_click(session, serial).await;
            }
            packet @ ClientPacket::TargetResponse { .. } => {
                self.handle_target_response(session, packet).await;
            }
            ClientPacket::DoubleClick { serial, paperdoll } => {
                self.handle_double_click(session, serial, paperdoll).await;
            }
            ClientPacket::GumpResponse {
                serial,
                gump_id,
                button,
                ..
            } => {
                if gump_id == crafting::CRAFT_GUMP {
                    self.answer_craft_menu(session, serial, button).await;
                } else {
                    debug!(?session, %serial, gump_id, "0xB1 to a gump this shard never sends");
                }
            }
            ClientPacket::UnicodeSpeechRequest {
                speech_type,
                hue,
                font,
                lang,
                keywords,
                text,
            } => {
                let shouts_guards =
                    keywords.contains(&law::GUARDS_KEYWORD) || words::cries_for_guards(&text);
                self.handle_unicode_speech(session, speech_type, hue, font, lang, text)
                    .await;
                // Whoever has no breath left to speak is still helped.
                if shouts_guards && let Some(&caller) = self.session_to_serial.get(&session) {
                    self.call_guards(caller).await;
                }
            }
            ClientPacket::Capabilities { announced } => {
                self.handle_capabilities(session, announced).await;
            }
            ClientPacket::SkillsExt(req) => {
                self.handle_skills_ext(session, req).await;
            }
            ClientPacket::SecureTrade { container, action } => {
                self.handle_trade_action(session, container, action).await;
            }
            ClientPacket::MenuRequest { serial } => {
                self.handle_menu_request(session, serial).await;
            }
            ClientPacket::MenuPick { serial, index } => {
                self.handle_menu_pick(session, serial, index).await;
            }
            ClientPacket::Party(request) => {
                self.handle_party_request(session, request).await;
            }
            ClientPacket::Ui(event) => self.handle_ui_event(session, event).await,
            ClientPacket::GeneralInfo {
                subcommand,
                payload,
            } => {
                debug!(
                    ?session,
                    subcommand = format_args!("0x{subcommand:04X}"),
                    len = payload.len(),
                    "0xBF general info ignored"
                );
            }
            ClientPacket::Unknown {
                packet_id: 0x07,
                raw,
            } => {
                self.handle_lift_request(session, &raw).await;
            }
            ClientPacket::Unknown {
                packet_id: 0x08,
                raw,
            } => {
                self.handle_drop_request(session, &raw).await;
            }
            ClientPacket::Unknown {
                packet_id: 0x3B,
                raw,
            } => {
                self.handle_buy_order(session, &raw).await;
            }
            ClientPacket::Unknown {
                packet_id: 0x9F,
                raw,
            } => {
                self.handle_sell_order(session, &raw).await;
            }
            ClientPacket::Unknown {
                packet_id: 0x13,
                raw,
            } => {
                self.handle_equip_request(session, &raw).await;
            }
            ClientPacket::MapHashes(answer) => {
                self.compare_hashes(session, &answer);
            }
            ClientPacket::Unknown { packet_id, raw } => {
                debug!(
                    ?session,
                    packet_id = format_args!("0x{packet_id:02X}"),
                    len = raw.len(),
                    "unhandled client packet ignored"
                );
            }
        }
    }
}
