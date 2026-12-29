use extism_pdk::*;
use serde_json::{json, Value};

#[host_fn]
extern "ExtismHost" {
    fn read_file(request: String) -> String;
}

#[plugin_fn]
pub fn tool(input: String) -> FnResult<String> {
    let input: Value = serde_json::from_str(&input)?;
    let request = json!({"path": input["args"]["path"]}).to_string();
    let reply: Value = serde_json::from_str(&unsafe { read_file(request)? })?;
    if let Some(error) = reply["error"].as_str() {
        return Err(Error::msg(error.to_owned()).into());
    }
    Ok(json!(reply["ok"]["text"]).to_string())
}
