//! Visual effect wire packets: `0x70` (28 bytes) and `0xC0` (36 bytes, hued/render mode).
//!
//! Verified against ModernUO `OutgoingEffectPackets.cs` and ClassicUO `PacketHandlers.cs`
//! (both fixed-length big-endian in `crates/uo-types/src/packet_table.rs`).

use uo_types::{Point3D, Serial};

use crate::codec::{PacketReader, PacketWriter, ProtocolError};

/// Effect travel/anchor mode in packets `0x70` and `0xC0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectKind {
    /// Moving projectile traveling from `source`/`from` to `target`/`to` (`0x00`).
    Moving,
    /// Lightning striking `source`, at `from` (`0x01`): the client reads neither `target` nor
    /// `to`, so the mobile struck is the source (ModernUO `CreateBoltEffect`).
    Lightning,
    /// Fixed visual effect at world coordinates `from` (`0x02`).
    FixedPos,
    /// Fixed visual effect anchored to `source` (`0x03`).
    FixedTarget,
}

impl EffectKind {
    /// Wire byte code for this effect mode.
    #[must_use]
    pub const fn to_wire(self) -> u8 {
        match self {
            Self::Moving => 0x00,
            Self::Lightning => 0x01,
            Self::FixedPos => 0x02,
            Self::FixedTarget => 0x03,
        }
    }

    /// Parses a wire byte code (`0..=3`).
    #[must_use]
    pub const fn from_wire(raw: u8) -> Option<Self> {
        match raw {
            0x00 => Some(Self::Moving),
            0x01 => Some(Self::Lightning),
            0x02 => Some(Self::FixedPos),
            0x03 => Some(Self::FixedTarget),
            _ => None,
        }
    }
}

/// Shared payload of `0x70` (GraphicalEffect, 28 bytes) and `0xC0` (HuedEffect, 36 bytes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VisualEffect {
    /// Travel/anchor mode.
    pub kind: EffectKind,
    /// Source entity serial (`Serial::ZERO` when anchored only by coordinates).
    pub source: Serial,
    /// Target entity serial (`Serial::ZERO` when anchored only by coordinates).
    pub target: Serial,
    /// Static item graphic ID for the effect animation (`0` for lightning).
    pub item_id: u16,
    /// Source world coordinates.
    pub from: Point3D,
    /// Target world coordinates.
    pub to: Point3D,
    /// Travel speed (`0..=10` typical).
    pub speed: u8,
    /// Effect duration in frames.
    pub duration: u8,
    /// Keep facing constant instead of turning toward target.
    pub fixed_direction: bool,
    /// Play explosion frame upon arrival.
    pub explode: bool,
}

fn write_body(w: &mut PacketWriter, effect: &VisualEffect) {
    w.write_u8(effect.kind.to_wire());
    w.write_serial(effect.source);
    w.write_serial(effect.target);
    w.write_u16_be(effect.item_id);
    w.write_u16_be(effect.from.x);
    w.write_u16_be(effect.from.y);
    w.write_i8(effect.from.z);
    w.write_u16_be(effect.to.x);
    w.write_u16_be(effect.to.y);
    w.write_i8(effect.to.z);
    w.write_u8(effect.speed);
    w.write_u8(effect.duration);
    w.write_u16_be(0); // unknown/reserved
    w.write_u8(u8::from(effect.fixed_direction));
    w.write_u8(u8::from(effect.explode));
}

fn read_body(r: &mut PacketReader<'_>, field: &'static str) -> Result<VisualEffect, ProtocolError> {
    let raw_kind = r.read_u8()?;
    let kind = EffectKind::from_wire(raw_kind).ok_or(ProtocolError::FieldOutOfRange {
        field,
        value: u32::from(raw_kind),
    })?;
    let source = r.read_serial()?;
    let target = r.read_serial()?;
    let item_id = r.read_u16_be()?;
    let from_x = r.read_u16_be()?;
    let from_y = r.read_u16_be()?;
    let from_z = r.read_i8()?;
    let to_x = r.read_u16_be()?;
    let to_y = r.read_u16_be()?;
    let to_z = r.read_i8()?;
    let speed = r.read_u8()?;
    let duration = r.read_u8()?;
    let _unknown = r.read_u16_be()?;
    let fixed_direction = r.read_u8()? != 0;
    let explode = r.read_u8()? != 0;
    Ok(VisualEffect {
        kind,
        source,
        target,
        item_id,
        from: Point3D::new(from_x, from_y, from_z),
        to: Point3D::new(to_x, to_y, to_z),
        speed,
        duration,
        fixed_direction,
        explode,
    })
}

/// Encodes `0x70` GraphicalEffect (28 bytes fixed, big-endian).
pub(crate) fn encode_graphical_effect(effect: &VisualEffect) -> Result<Vec<u8>, ProtocolError> {
    let mut w = PacketWriter::fixed(0x70, 28);
    write_body(&mut w, effect);
    w.finish()
}

/// Decodes `0x70` GraphicalEffect (28 bytes fixed, big-endian).
pub(crate) fn decode_graphical_effect(
    r: &mut PacketReader<'_>,
) -> Result<VisualEffect, ProtocolError> {
    read_body(r, "0x70 effect kind")
}

/// Encodes `0xC0` HuedEffect (36 bytes fixed, big-endian).
pub(crate) fn encode_hued_effect(
    effect: &VisualEffect,
    hue: u32,
    render_mode: u32,
) -> Result<Vec<u8>, ProtocolError> {
    let mut w = PacketWriter::fixed(0xC0, 36);
    write_body(&mut w, effect);
    w.write_u32_be(hue);
    w.write_u32_be(render_mode);
    w.finish()
}

/// Decodes `0xC0` HuedEffect (36 bytes fixed, big-endian).
pub(crate) fn decode_hued_effect(
    r: &mut PacketReader<'_>,
) -> Result<(VisualEffect, u32, u32), ProtocolError> {
    let effect = read_body(r, "0xC0 effect kind")?;
    let hue = r.read_u32_be()?;
    let render_mode = r.read_u32_be()?;
    Ok((effect, hue, render_mode))
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use uo_types::{ClientVersion, Point3D, Serial};

    use super::{EffectKind, VisualEffect};
    use crate::{ProtocolError, ServerPacket, decode_server_packet, encode_server_packet};

    fn sample(kind: EffectKind) -> VisualEffect {
        VisualEffect {
            kind,
            source: Serial::new(0x0000_0001),
            target: Serial::new(0x0000_0002),
            item_id: 0x36D4,
            from: Point3D::new(64, 65, -3),
            to: Point3D::new(68, 69, 4),
            speed: 7,
            duration: 10,
            fixed_direction: true,
            explode: false,
        }
    }

    #[test]
    fn graphical_effect_0x70_roundtrip_and_length() {
        let effect = sample(EffectKind::Lightning);
        let pkt = ServerPacket::GraphicalEffect(effect);
        let wire = encode_server_packet(&pkt).expect("encode 0x70");
        assert_eq!(wire.len(), 28);
        assert_eq!(wire[0], 0x70);
        assert_eq!(wire[1], 0x01);
        assert_eq!(
            decode_server_packet(&wire, ClientVersion::DEFAULT_CLASSIC_UO).expect("decode 0x70"),
            pkt
        );
    }

    /// Bytes written by hand from ClassicUO `PacketHandlers.GraphicEffect`, so two fields
    /// swapped in both our reader and our writer do not pass.
    #[test]
    fn graphical_effect_0x70_bytes_are_the_clients() {
        let packet = ServerPacket::GraphicalEffect(VisualEffect {
            kind: EffectKind::FixedTarget,
            source: Serial::new(0x0102_0304),
            target: Serial::new(0x0506_0708),
            item_id: 0x36D4,
            from: Point3D::new(0x1112, 0x1314, -3),
            to: Point3D::new(0x2122, 0x2324, 4),
            speed: 7,
            duration: 10,
            fixed_direction: true,
            explode: false,
        });
        let expected = [
            0x70, 0x03, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x36, 0xD4, 0x11, 0x12,
            0x13, 0x14, 0xFD, 0x21, 0x22, 0x23, 0x24, 0x04, 0x07, 0x0A, 0x00, 0x00, 0x01, 0x00,
        ];
        assert_eq!(
            encode_server_packet(&packet).expect("encode 0x70").as_ref(),
            expected
        );
    }

    #[test]
    fn hued_effect_0xc0_roundtrip_and_length() {
        let effect = sample(EffectKind::Moving);
        let pkt = ServerPacket::HuedEffect {
            effect,
            hue: 0x0000_0044,
            render_mode: 0x0000_0002,
        };
        let wire = encode_server_packet(&pkt).expect("encode 0xC0");
        assert_eq!(wire.len(), 36);
        assert_eq!(wire[0], 0xC0);
        assert_eq!(wire[1], 0x00);
        assert_eq!(&wire[28..32], &0x0000_0044u32.to_be_bytes());
        assert_eq!(&wire[32..36], &0x0000_0002u32.to_be_bytes());
        assert_eq!(
            decode_server_packet(&wire, ClientVersion::DEFAULT_CLASSIC_UO).expect("decode 0xC0"),
            pkt
        );
    }

    #[test]
    fn effects_reject_truncated_and_invalid_kind() {
        let g = encode_server_packet(&ServerPacket::GraphicalEffect(sample(EffectKind::FixedPos)))
            .expect("encode 0x70");
        for cut in 1..g.len() {
            assert!(
                decode_server_packet(&g[..cut], ClientVersion::DEFAULT_CLASSIC_UO).is_err(),
                "0x70 cut at {cut} must err"
            );
        }
        let mut bad_g = g;
        bad_g[1] = 0x04;
        assert!(matches!(
            decode_server_packet(&bad_g, ClientVersion::DEFAULT_CLASSIC_UO),
            Err(ProtocolError::FieldOutOfRange {
                field: "0x70 effect kind",
                value: 4
            })
        ));

        let h = encode_server_packet(&ServerPacket::HuedEffect {
            effect: sample(EffectKind::FixedTarget),
            hue: 0x0026,
            render_mode: 0,
        })
        .expect("encode 0xC0");
        for cut in 1..h.len() {
            assert!(
                decode_server_packet(&h[..cut], ClientVersion::DEFAULT_CLASSIC_UO).is_err(),
                "0xC0 cut at {cut} must err"
            );
        }
        let mut bad_h = h;
        bad_h[1] = 0xFF;
        assert!(matches!(
            decode_server_packet(&bad_h, ClientVersion::DEFAULT_CLASSIC_UO),
            Err(ProtocolError::FieldOutOfRange {
                field: "0xC0 effect kind",
                value: 255
            })
        ));
    }
}
