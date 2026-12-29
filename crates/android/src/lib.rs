use epistle_client::Session;
use epistle_protocol::Command;
uniffi::setup_scaffolding!();

#[uniffi::export]
pub fn exchange(server: String, token: String, command: String) -> String {
    let run = || -> Result<String, String> {
        let cmd: Command = serde_json::from_str(&command).map_err(|e| e.to_string())?;
        let inbox = Session::new(server, token)?.request(&cmd)?;
        serde_json::to_string(&inbox).map_err(|e| e.to_string())
    };
    run().unwrap_or_else(|error| serde_json::json!({"error":error}).to_string())
}
