//! Linking a playit.gg account.

use super::secret::write_secret;
use super::tunnel::announce_agent;
use super::{AGENT_VERSION, API_BASE, emit_claim};
use playit_api_client::PlayitApi;
use playit_api_client::api::{ClaimAgentType, ClaimSetupResponse, ReqClaimExchange, ReqClaimSetup};
use rand::RngCore;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

const CLAIM_BASE: &str = "https://playit.gg/claim";

/// Counts disconnects, so a claim from before one never saves its key.
static DISCONNECTS: AtomicU64 = AtomicU64::new(0);

/// Calls off every claim still waiting for approval.
pub(in crate::app) fn cancel_pending_claims() {
    DISCONNECTS.fetch_add(1, Ordering::SeqCst);
}

/// A fresh random claim code (10 hex chars, matching the official agent).
pub(in crate::app) fn generate_claim_code() -> String {
    let mut bytes = [0u8; 5];
    rand::thread_rng().fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The browser URL a user visits to approve a claim code.
pub(in crate::app) fn claim_url(code: &str) -> String {
    format!("{CLAIM_BASE}/{code}?type=self-managed&name=mserve")
}

/// Drives a claim to completion: polls `claim_setup` until the user approves (or
/// rejects/expires), exchanges the code for the agent secret, persists it, and
/// emits `playit-claim-state` transitions throughout. Runs on the async runtime.
pub(in crate::app) async fn drive_claim(app: tauri::AppHandle, code: String) {
    let api = PlayitApi::create(API_BASE.to_string(), None);
    let url = claim_url(&code);
    let started_at = DISCONNECTS.load(Ordering::SeqCst);
    let canceled = || DISCONNECTS.load(Ordering::SeqCst) != started_at;
    emit_claim(&app, "pending", Some(url.clone()), None);

    // The user has to visit the URL and approve, so allow a generous wall-clock.
    let deadline = Instant::now() + Duration::from_secs(300);
    loop {
        if canceled() {
            return;
        }
        if Instant::now() >= deadline {
            emit_claim(
                &app,
                "error",
                None,
                Some("Claim timed out. Try again.".to_string()),
            );
            return;
        }

        match api
            .claim_setup(ReqClaimSetup {
                code: code.clone(),
                agent_type: ClaimAgentType::SelfManaged,
                version: AGENT_VERSION.to_string(),
            })
            .await
        {
            Ok(ClaimSetupResponse::UserAccepted) => break,
            Ok(ClaimSetupResponse::UserRejected) => {
                emit_claim(&app, "error", None, Some("Claim was rejected.".to_string()));
                return;
            }
            // Still waiting for the user to visit / approve.
            Ok(ClaimSetupResponse::WaitingForUserVisit | ClaimSetupResponse::WaitingForUser) => {}
            Err(err) => {
                // Transient/network errors are retried until the deadline; the
                // terminal ones (expired/invalid) will keep failing and time out.
                eprintln!("[playit] claim_setup poll error: {err}");
            }
        }

        tokio::time::sleep(Duration::from_secs(3)).await;
    }

    // Approved: exchange the code for the permanent secret (may briefly report
    // NotAccepted while the approval propagates).
    loop {
        if canceled() {
            return;
        }
        if Instant::now() >= deadline {
            emit_claim(
                &app,
                "error",
                None,
                Some("Claim timed out. Try again.".to_string()),
            );
            return;
        }
        match api
            .claim_exchange(ReqClaimExchange { code: code.clone() })
            .await
        {
            Ok(secret) => {
                if canceled() {
                    return;
                }
                if let Err(err) = write_secret(&app, &secret.secret_key) {
                    emit_claim(
                        &app,
                        "error",
                        None,
                        Some(format!("Failed to save secret: {err}")),
                    );
                    return;
                }
                emit_claim(&app, "claimed", None, None);
                // playit's claim page waits for the agent to connect once.
                announce_agent(secret.secret_key).await;
                return;
            }
            Err(err) => {
                eprintln!("[playit] claim_exchange not ready: {err}");
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        }
    }
}
