//! Op-log cases: Secure trades.

use uo_ecsr::{EconomyCmd, GameCommand, TradeSide};
use uo_types::Serial;

use super::{Case, record};

pub(super) fn cases() -> Vec<Case> {
    let mobile = Serial::new(1);
    vec![Case {
        record: record(
            GameCommand::Economy(EconomyCmd::Trade {
                first: TradeSide {
                    mobile,
                    pack: Serial::new(0x4000_0001),
                    gives: vec![Serial::new(0x4000_0005), Serial::new(0x4000_0006)],
                },
                second: TradeSide {
                    mobile: Serial::new(0x0000_0002),
                    pack: Serial::new(0x4000_0002),
                    gives: Vec::new(),
                },
            }),
            Ok(()),
        ),
        kind: 250,
        payload: concat!(
            r#"{"first":{"mobile":"0x00000001","pack":"0x40000001","#,
            r#""gives":["0x40000005","0x40000006"]},"#,
            r#""second":{"mobile":"0x00000002","pack":"0x40000002","gives":[]},"result":"ok"}"#
        ),
    }]
}
