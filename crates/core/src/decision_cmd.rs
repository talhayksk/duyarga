//! `findings.decide` / `findings.clearDecision` — file-non-changing per-finding
//! decisions (#06): "Öyle kalsın / Dokunma" (`leave` → `untouched_user_decision`)
//! and "Risk kabul edildi" (`accept_risk` → `risk_accepted`). No approval gate,
//! no file access; every transition (and its reversal) is appended to
//! `finding_decisions` with who/when/option/note.

use crate::engine::{
    finding_not_found, new_id, normalize_client_request_id, now_utc, parse_params, to_value,
    Engine, LOCAL_USER,
};
use crate::mapping::{
    decision_row_to_record, finding_row_to_detail, finding_row_to_item, map_store_error,
    map_write_error,
};
use duyarga_contract::commands::*;
use duyarga_contract::error::{ApiError, ErrorCode};
use duyarga_contract::event::{Event, FindingsUpdatedEvent};
use duyarga_contract::vocab::{FindingDecisionOption, FindingStatus};
use duyarga_store::db::immediate_transaction;
use duyarga_store::repos::{decisions, findings};
use duyarga_store::rows::{DecisionRow, FindingRow, NewDecisionRow};
use serde_json::{json, Value};
use std::collections::BTreeSet;

fn not_decidable(id: &str, status: FindingStatus, option: &str) -> ApiError {
    ApiError::with_details(
        ErrorCode::FindingNotDecidable,
        format!(
            "Finding {id} in status '{}' does not accept the '{option}' decision.",
            status.as_str()
        ),
        json!({ "finding_id": id, "status": status.as_str(), "option": option }),
    )
}

fn item_from_history(
    row: &FindingRow,
    history: Option<&Vec<DecisionRow>>,
) -> Result<FindingListItem, ApiError> {
    let records = history
        .map(|rows| rows.iter().map(decision_row_to_record).collect())
        .unwrap_or_default();
    finding_row_to_item(row, records)
}

impl Engine {
    pub(crate) fn cmd_findings_decide(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: FindingsDecideParams = parse_params(params)?;
        if p.finding_ids.is_empty() {
            return Err(ApiError::param("finding_ids", "finding_ids must not be empty"));
        }
        if p.finding_ids.len() > 200 {
            return Err(ApiError::param("finding_ids", "at most 200 findings can be decided per call"));
        }
        let note = p
            .note
            .as_deref()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty());
        if let Some(note) = note {
            if note.chars().count() > 1000 {
                return Err(ApiError::param("note", "note must be at most 1000 characters"));
            }
        }
        let client_request_id = normalize_client_request_id(p.client_request_id.as_deref())?;

        // De-duplicate ids while preserving request order.
        let mut ids: Vec<String> = Vec::with_capacity(p.finding_ids.len());
        for id in &p.finding_ids {
            let id = id.trim();
            if id.is_empty() {
                return Err(ApiError::param("finding_ids", "finding_ids must not contain empty ids"));
            }
            if !ids.iter().any(|x| x == id) {
                ids.push(id.to_string());
            }
        }

        let (option_str, target_status) = match p.option {
            FindingDecisionOption::Leave => ("leave", FindingStatus::UntouchedUserDecision),
            FindingDecisionOption::AcceptRisk => ("accept_risk", FindingStatus::RiskAccepted),
        };
        let now = now_utc();
        let is_bulk = ids.len() > 1;

        let mut guard = self.db.conn();

        // Load + validate every target before writing anything (all-or-nothing).
        let mut rows: Vec<FindingRow> = Vec::with_capacity(ids.len());
        for id in &ids {
            let row = findings::get(&guard, id)
                .map_err(map_store_error)?
                .ok_or_else(|| finding_not_found(id))?;
            rows.push(row);
        }

        // Idempotent replay of a client request: no new history rows, current state returned.
        let replay = match &client_request_id {
            Some(cid) => decisions::client_request_exists(&guard, cid).map_err(map_store_error)?,
            None => false,
        };

        let mut touched_sessions: BTreeSet<String> = BTreeSet::new();
        if !replay {
            for row in &rows {
                if row.status == target_status {
                    continue; // same option again: idempotent, no duplicate history row
                }
                if matches!(row.status, FindingStatus::FixedUnverified | FindingStatus::Verified) {
                    return Err(not_decidable(&row.id, row.status, option_str));
                }
            }
            let mut changed_rows: Vec<(String, FindingStatus, String, String)> = Vec::new();
            for row in &rows {
                if row.status == target_status {
                    continue;
                }
                changed_rows.push((
                    row.id.clone(),
                    row.status,
                    new_id(),
                    row.session_id.clone(),
                ));
            }
            if !changed_rows.is_empty() {
                // Single transaction: status update + append-only history row per changed finding.
                immediate_transaction(&mut guard, |tx| {
                    for (finding_id, before, decision_id, session_id) in &changed_rows {
                        findings::set_decision_status(tx, finding_id, target_status, &now)?;
                        decisions::insert(
                            tx,
                            &NewDecisionRow {
                                id: decision_id,
                                finding_id,
                                session_id,
                                option: option_str,
                                status_before: *before,
                                status_after: target_status,
                                user_note: note,
                                own_proposal_text: None,
                                ai_call_id: None,
                                fix_id: None,
                                approval_id: None,
                                rescan_scan_id: None,
                                outcome: Some("not_applicable"),
                                is_bulk,
                                decided_by: LOCAL_USER,
                                decided_at: &now,
                                client_request_id: client_request_id.as_deref(),
                            },
                        )?;
                    }
                    Ok(())
                })
                .map_err(map_write_error)?;
                for (_, _, _, session_id) in &changed_rows {
                    touched_sessions.insert(session_id.clone());
                }
            }
        }

        let histories = decisions::for_findings(&guard, &ids).map_err(map_store_error)?;
        let mut items = Vec::with_capacity(ids.len());
        for id in &ids {
            let row = findings::get(&guard, id)
                .map_err(map_store_error)?
                .ok_or_else(|| finding_not_found(id))?;
            items.push(item_from_history(&row, histories.get(id))?);
        }
        drop(guard);

        for session_id in touched_sessions {
            self.emit(Event::FindingsUpdated(FindingsUpdatedEvent { session_id }));
        }
        to_value(FindingsDecideResult { items })
    }

    pub(crate) fn cmd_findings_clear_decision(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: FindingsClearDecisionParams = parse_params(params)?;
        let id = p.finding_id.trim();
        if id.is_empty() {
            return Err(ApiError::param("finding_id", "finding_id must not be empty"));
        }
        let now = now_utc();
        let mut guard = self.db.conn();
        let row = findings::get(&guard, id)
            .map_err(map_store_error)?
            .ok_or_else(|| finding_not_found(id))?;
        let mut changed = false;
        let session_id = row.session_id.clone();
        match row.status {
            FindingStatus::Open => {
                // Nothing to undo: idempotent, no history row.
            }
            FindingStatus::UntouchedUserDecision | FindingStatus::RiskAccepted => {
                let decision_id = new_id();
                immediate_transaction(&mut guard, |tx| {
                    findings::set_decision_status(tx, &row.id, FindingStatus::Open, &now)?;
                    decisions::insert(
                        tx,
                        &NewDecisionRow {
                            id: &decision_id,
                            finding_id: &row.id,
                            session_id: &row.session_id,
                            option: "clear_decision",
                            status_before: row.status,
                            status_after: FindingStatus::Open,
                            user_note: None,
                            own_proposal_text: None,
                            ai_call_id: None,
                            fix_id: None,
                            approval_id: None,
                            rescan_scan_id: None,
                            outcome: Some("not_applicable"),
                            is_bulk: false,
                            decided_by: LOCAL_USER,
                            decided_at: &now,
                            client_request_id: None,
                        },
                    )?;
                    Ok(())
                })
                .map_err(map_write_error)?;
                changed = true;
            }
            other => return Err(not_decidable(&row.id, other, "clear_decision")),
        }
        let updated = findings::get(&guard, id)
            .map_err(map_store_error)?
            .ok_or_else(|| finding_not_found(id))?;
        let history: Vec<DecisionRow> = decisions::for_finding(&guard, id).map_err(map_store_error)?;
        let detail = finding_row_to_detail(
            &updated,
            history.iter().map(decision_row_to_record).collect(),
        )?;
        drop(guard);
        if changed {
            self.emit(Event::FindingsUpdated(FindingsUpdatedEvent { session_id }));
        }
        to_value(detail)
    }
}
