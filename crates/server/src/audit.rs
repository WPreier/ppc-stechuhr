// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Audit-Log als Hash-Kette (ADR-0005).
//!
//! Je Mandant gibt es eine Kette, dazu eine mandantenlose „System“-Kette (Anmeldungen).
//! `hash = SHA-256(prev_hash ‖ kanonisches JSON)`, das erste Glied hat `prev_hash = 0³²`.
//! Das kanonische JSON enthält alle Spalten außer `seq` und `hash`, Schlüssel sortiert,
//! Zeitstempel als RFC 3339 (UTC, Mikrosekunden). Ein Advisory-Lock je Kette sorgt
//! dafür, dass parallele Transaktionen die Kette nicht verzweigen.

use serde_json::{Value, json};
use tokio_postgres::GenericClient;
use uuid::Uuid;

use crate::crypto;

pub const GENESIS: [u8; 32] = [0u8; 32];

#[derive(Debug, Clone)]
pub struct Event<'a> {
    pub organization_id: Option<Uuid>,
    pub actor_user_id: Option<Uuid>,
    pub action: &'a str,
    pub entity: &'a str,
    pub entity_id: Option<Uuid>,
    /// Nur Strings, ganze Zahlen, Booleans, Arrays und Objekte (keine Gleitkommazahlen),
    /// damit die Darstellung nach dem Umweg über `jsonb` identisch bleibt.
    pub payload: Value,
}

fn chain_key(org: Option<Uuid>) -> String {
    org.map_or_else(|| "audit:system".to_owned(), |o| format!("audit:{o}"))
}

/// Kanonische Bytes eines Eintrags (Grundlage des Hashes).
#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn canonical(
    org: Option<Uuid>,
    ts: &str,
    actor: Option<Uuid>,
    action: &str,
    entity: &str,
    entity_id: Option<Uuid>,
    payload: &Value,
    prev_hash: &[u8],
) -> Vec<u8> {
    // serde_json::Map ist ein BTreeMap: Schlüssel werden sortiert ausgegeben.
    json!({
        "action": action,
        "actor_user_id": actor.map(|u| u.to_string()),
        "entity": entity,
        "entity_id": entity_id.map(|u| u.to_string()),
        "organization_id": org.map(|u| u.to_string()),
        "payload": payload,
        "prev_hash": crypto::hex_encode(prev_hash),
        "ts": ts,
    })
    .to_string()
    .into_bytes()
}

#[must_use]
pub fn chain_hash(prev_hash: &[u8], canonical: &[u8]) -> [u8; 32] {
    let mut buf = Vec::with_capacity(prev_hash.len() + canonical.len());
    buf.extend_from_slice(prev_hash);
    buf.extend_from_slice(canonical);
    crypto::sha256(&buf)
}

/// Hängt einen Eintrag an die passende Kette an. Muss innerhalb einer Transaktion laufen;
/// bei mandantenbezogenen Einträgen muss der Mandanten-Kontext gesetzt sein.
pub async fn append<C: GenericClient>(tx: &C, ev: &Event<'_>) -> Result<i64, tokio_postgres::Error> {
    if ev.organization_id.is_none() {
        tx.execute("SELECT set_config('stechuhr.audit_system', 'on', true)", &[]).await?;
    }
    tx.execute("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))", &[&chain_key(ev.organization_id)]).await?;
    let prev: Vec<u8> = tx
        .query_opt(
            "SELECT hash FROM audit_log WHERE organization_id IS NOT DISTINCT FROM $1 ORDER BY seq DESC LIMIT 1",
            &[&ev.organization_id],
        )
        .await?
        .map_or_else(|| GENESIS.to_vec(), |r| r.get(0));
    let ts: String = tx.query_one("SELECT stechuhr_rfc3339(clock_timestamp())", &[]).await?.get(0);
    let bytes =
        canonical(ev.organization_id, &ts, ev.actor_user_id, ev.action, ev.entity, ev.entity_id, &ev.payload, &prev);
    let hash = chain_hash(&prev, &bytes);
    let payload = ev.payload.to_string();
    let row = tx
        .query_one(
            "INSERT INTO audit_log (organization_id, ts, actor_user_id, action, entity, entity_id, payload, prev_hash, hash)
             VALUES ($1, $2::text::timestamptz, $3, $4, $5, $6, $7::text::jsonb, $8, $9) RETURNING seq",
            &[
                &ev.organization_id,
                &ts,
                &ev.actor_user_id,
                &ev.action,
                &ev.entity,
                &ev.entity_id,
                &payload,
                &prev,
                &hash.as_slice(),
            ],
        )
        .await?;
    if ev.organization_id.is_none() {
        tx.execute("SELECT set_config('stechuhr.audit_system', '', true)", &[]).await?;
    }
    Ok(row.get(0))
}

/// Ergebnis einer Kettenprüfung.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Ok {
        entries: u64,
    },
    /// `reason` ist ein Schlüssel im Betriebskatalog (`i18n/ops`).
    Broken {
        seq: i64,
        reason: &'static str,
    },
}

/// Prüft eine Kette vollständig. Für Mandanten muss der Mandanten-Kontext gesetzt sein,
/// für die System-Kette `stechuhr.audit_system = 'on'`.
pub async fn verify<C: GenericClient>(c: &C, org: Option<Uuid>) -> Result<Verdict, tokio_postgres::Error> {
    let rows = c
        .query(
            "SELECT seq, organization_id, stechuhr_rfc3339(ts), actor_user_id, action, entity, entity_id,
                    payload::text, prev_hash, hash
             FROM audit_log WHERE organization_id IS NOT DISTINCT FROM $1 ORDER BY seq",
            &[&org],
        )
        .await?;
    let mut prev = GENESIS.to_vec();
    let mut n = 0u64;
    for r in &rows {
        let seq: i64 = r.get(0);
        let row_prev: Vec<u8> = r.get(8);
        let row_hash: Vec<u8> = r.get(9);
        if row_prev != prev {
            return Ok(Verdict::Broken { seq, reason: "err.chain_prev" });
        }
        let payload_text: String = r.get(7);
        let Ok(payload) = serde_json::from_str::<Value>(&payload_text) else {
            return Ok(Verdict::Broken { seq, reason: "err.chain_json" });
        };
        let ts: String = r.get(2);
        let action: String = r.get(4);
        let entity: String = r.get(5);
        let bytes = canonical(r.get(1), &ts, r.get(3), &action, &entity, r.get(6), &payload, &row_prev);
        if chain_hash(&row_prev, &bytes).as_slice() != row_hash.as_slice() {
            return Ok(Verdict::Broken { seq, reason: "err.chain_hash" });
        }
        prev = row_hash;
        n += 1;
    }
    Ok(Verdict::Ok { entries: n })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_is_sorted_and_stable() {
        let org = Uuid::nil();
        let b = canonical(
            Some(org),
            "2026-12-19T00:00:00.000000Z",
            None,
            "a",
            "e",
            None,
            &json!({"z":1,"a":true}),
            &GENESIS,
        );
        let s = String::from_utf8(b).unwrap();
        assert!(s.starts_with("{\"action\":\"a\",\"actor_user_id\":null,\"entity\":\"e\""), "{s}");
        assert!(s.contains("\"payload\":{\"a\":true,\"z\":1}"), "{s}");
        let h1 = chain_hash(&GENESIS, s.as_bytes());
        let h2 = chain_hash(&GENESIS, s.as_bytes());
        assert_eq!(h1, h2);
        assert_ne!(h1, chain_hash(&[1u8; 32], s.as_bytes()));
    }
}
