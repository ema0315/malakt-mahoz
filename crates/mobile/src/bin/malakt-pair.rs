use anyhow::{ensure, Result};
use malakt_mobile::Client;
use serde_json::{json, Value};
use std::{env, io, thread, time::Duration};

fn ask(message: &str) -> Result<String> {
    println!("{message}");
    let mut text = String::new();
    io::stdin().read_line(&mut text)?;
    Ok(text.trim().to_owned())
}

fn call(client: &mut Client, request: Value) -> Result<Value> {
    let result: Value = serde_json::from_str(&client.call(&request.to_string()))?;
    if let Some(message) = result["error"].as_str() {
        anyhow::bail!("{message}");
    }
    Ok(result)
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args().collect();
    ensure!(
        args.len() == 5 && matches!(args[3].as_str(), "listen" | "connect"),
        "malakt-pair <DB> tasks|bots|profile|work|bot_details listen|connect <IPv4:port>"
    );
    ensure!(
        std::path::Path::new(&args[1]).is_file(),
        "プロファイルの DB を指定してください"
    );
    let mut client = Client::open(&args[1])?;
    let address = call(
        &mut client,
        json!({"op":"start","selection":args[2],"address":args[4],"listen":args[3]=="listen"}),
    )?;
    println!("接続先 {}　範囲 {}", address["address"], args[2]);
    loop {
        thread::sleep(Duration::from_millis(200));
        let event = call(&mut client, json!({"op":"poll"}))?;
        if let Some(code) = event["code"].as_str() {
            println!("照合コード　{code}");
            ensure!(ask("相手の端末とコード全体・範囲を比較し、一致していて送信を許可する場合だけ yes と入力")?=="yes","中止しました");
            call(&mut client, json!({"op":"approve","code":code}))?;
        }
        if let Some(changes) = event["changes"].as_array() {
            let mut choices = Vec::new();
            for change in changes {
                println!("{}", serde_json::to_string_pretty(change)?);
                if change["conflict"] == true {
                    let choice = ask("手元を使う場合は local、相手を使う場合は remote と入力")?;
                    ensure!(
                        matches!(choice.as_str(), "local" | "remote"),
                        "中止しました"
                    );
                    choices.push(choice == "remote");
                }
            }
            ensure!(
                ask("この端末に反映する場合は yes と入力")? == "yes",
                "中止しました"
            );
            call(&mut client, json!({"op":"apply","choices":choices}))?;
            println!("この端末に反映しました");
            return Ok(());
        }
    }
}
