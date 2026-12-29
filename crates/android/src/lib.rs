use epistle_client::Session;
use epistle_protocol::Command;
use std::sync::Mutex;
uniffi::setup_scaffolding!();

// Keep one foreground account and its database open across Compose calls.
static ACTIVE: Mutex<Option<(String, String, Session)>> = Mutex::new(None);
#[uniffi::export]
pub fn needs_sync() -> bool {
    ACTIVE
        .try_lock()
        .is_ok_and(|a| a.as_ref().is_none_or(|(_, _, s)| s.needs_sync()))
}

#[uniffi::export]
pub fn exchange(server: String, token: String, directory: String, command: String) -> String {
    let run = || -> Result<String, String> {
        let cmd: Command = serde_json::from_str(&command).map_err(|e| e.to_string())?;
        let mut active = ACTIVE.lock().map_err(|_| "client unavailable")?;
        if active
            .as_ref()
            .is_none_or(|(u, t, _)| u != &server || t != &token)
        {
            *active = None;
            let s = Session::open(server.clone(), token.clone(), directory.as_ref())
                .map_err(|e| e.to_string())?;
            *active = Some((server, token, s));
        }
        let inbox = active.as_ref().unwrap().2.request(&cmd)?;
        serde_json::to_string(&inbox).map_err(|e| e.to_string())
    };
    run().unwrap_or_else(|error| serde_json::json!({"error":error}).to_string())
}
