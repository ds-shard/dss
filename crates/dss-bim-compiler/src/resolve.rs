//! From parameters to numbers (RFC-0065 §5, step 1): the domains of `[params]`, `[derived]` in the
//! order it depends on itself, and the values the rest of a blueprint is made of.

use std::collections::BTreeMap;

use crate::expr::{Expr, Ratio, Value};
use crate::finding::{Finding, Guard};
use crate::source::{Blueprint, Param, Quantity};

/// The values of one instance of a blueprint.
#[derive(Debug)]
pub(crate) struct Scope {
    /// The parameters.
    pub(crate) params: Vec<(String, i64)>,
    values: BTreeMap<String, Value>,
}

impl Param {
    /// Whether `value` is one it may take. One with no bounds takes its default only: no guard
    /// has tried any other.
    fn takes(&self, value: i64) -> Result<(), String> {
        if value == self.default {
            // Checked like any other, below, where there are bounds.
        } else if self.min.is_none() || self.max.is_none() {
            return Err(format!(
                "{value}: with no min and max it is always {}",
                self.default
            ));
        }
        let (low, high) = (self.min.unwrap_or(value), self.max.unwrap_or(value));
        if !(low..=high).contains(&value) {
            return Err(format!("{value} lies outside {low}..={high}"));
        }
        match self.step {
            Some(step) if step <= 0 => Err(format!("a step of {step}")),
            Some(step) if value.rem_euclid(step) != 0 => {
                Err(format!("{value} is no multiple of {step}"))
            }
            _ => Ok(()),
        }
    }
}

/// Works out every value of `source` for `chosen`; what is not chosen takes its default.
pub(crate) fn resolve(
    source: &Blueprint,
    chosen: &BTreeMap<String, i64>,
) -> Result<Scope, Vec<Finding>> {
    let mut findings = Vec::new();
    let mut found = |place: String, why: String| {
        findings.push(Finding::new(Guard::DagIntegrity, place, why));
    };
    let mut values = BTreeMap::new();
    let mut params = Vec::new();
    for name in chosen.keys().filter(|&it| !source.params.contains_key(it)) {
        found(
            format!("params/{name}"),
            "there is no such parameter".into(),
        );
    }
    for (name, param) in &source.params {
        let value = chosen.get(name).copied().unwrap_or(param.default);
        for value in [param.default, value] {
            if let Err(why) = param.takes(value) {
                found(format!("params/{name}"), why);
                break;
            }
        }
        values.insert(name.clone(), Value::Number(Ratio::whole(value)));
        params.push((name.clone(), value));
    }

    let mut waiting = BTreeMap::new();
    for (name, text) in &source.derived {
        if source.params.contains_key(name) {
            found(
                format!("derived/{name}"),
                "a parameter has that name".into(),
            );
            continue;
        }
        match Expr::parse(text) {
            Ok(expr) => {
                waiting.insert(name.as_str(), expr);
            }
            Err(e) => found(format!("derived/{name}"), e.to_string()),
        }
    }
    // Whatever waits for nothing else that waits comes next; when nothing does, it is a cycle.
    while !waiting.is_empty() {
        let ready = waiting
            .iter()
            .find(|(_, expr)| expr.names().iter().all(|name| !waiting.contains_key(name)))
            .map(|(&name, _)| name);
        let Some(name) = ready else {
            let names: Vec<_> = waiting.keys().copied().collect();
            found(
                format!("derived/{}", names[0]),
                format!("a cycle: {} wait for each other", names.join(", ")),
            );
            break;
        };
        if let Some(expr) = waiting.remove(name) {
            match expr.eval(&values) {
                Ok(value) => {
                    values.insert(name.to_string(), value);
                }
                Err(e) => found(format!("derived/{name}"), e.to_string()),
            }
        }
    }
    if findings.is_empty() {
        Ok(Scope { params, values })
    } else {
        Err(findings)
    }
}

impl Scope {
    /// The whole number `quantity` comes to.
    pub(crate) fn whole(&self, place: &str, quantity: &Quantity) -> Result<i64, Finding> {
        let text = match quantity {
            Quantity::Number(n) => return Ok(*n),
            Quantity::Expr(text) => text,
        };
        let value = Expr::parse(text)
            .and_then(|expr| expr.eval(&self.values))
            .map_err(|e| Finding::new(Guard::DagIntegrity, place, e.to_string()))?;
        match value {
            Value::Number(n) if n.as_whole().is_some() => Ok(n.as_whole().unwrap_or_default()),
            other => Err(Finding::new(
                Guard::QuantizationContract,
                place,
                format!("`{text}` comes to {other}, which is not whole"),
            )),
        }
    }
}
