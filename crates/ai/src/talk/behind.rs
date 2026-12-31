use std::time::Duration;

pub const HEARD_GRACE: Duration = Duration::from_secs(1);

pub const STILL_RUNNING: &str =
    "The command is still running. It was not stopped. The result arrives in this chat when it finishes. A follow-up message from the user arrived, so read it first.";

pub fn ended_report(command: &str, text: &str) -> String {
    format!("The command running in the background has finished.\nCommand: {command}\n{text}")
}
