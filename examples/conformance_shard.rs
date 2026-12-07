//! The Rust shard the conformance suite tests (`conformance/README.md`).

use std::collections::HashMap;
use std::process::ExitCode;

use brok_sdk::prelude::*;
use serde_json::json;

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let name = std::env::var(brok_sdk::env::SHARD_NAME)?;
    let (client, mut inbox) = BrokClient::connect_from_env(&name, env!("CARGO_PKG_VERSION")).await?;
    client.subscribe([TopicPattern::new("conformance:*")?]).await?;

    // Replies to searches come back here: search event id to the request.
    let (found, mut searches) = tokio::sync::mpsc::channel(8);
    let mut waiting = HashMap::new();
    loop {
        tokio::select! {
            event = inbox.recv() => {
                let Some(event) = event else { break };
                match event.topic.as_str() {
                    "system:shutdown" => break,
                    "conformance:context" => {
                        let context = client.context();
                        let payload = json!({
                            "identity": client.identity(),
                            "workspace_root": context.workspace_root,
                            "settings": context.settings,
                        });
                        reply(&client, &event, "conformance:context.result", payload).await?;
                    }
                    "conformance:echo" => {
                        reply(&client, &event, "conformance:echo.result", event.payload.clone()).await?;
                    }
                    "conformance:search" => {
                        let query = event.payload["query"].as_str().unwrap_or_default();
                        let search = json!({ "query": query, "limit": 3 });
                        let search = Event::new(Topic::new("index:search")?, search);
                        let mut replies = client.request(search).await?;
                        waiting.insert(replies.request_id(), event);
                        let found = found.clone();
                        tokio::spawn(async move {
                            if let Some(Ok(result)) = replies.next().await {
                                let _ = found.send((replies.request_id(), result)).await;
                            }
                        });
                    }
                    _ => {}
                }
            }
            Some((search, result)) = searches.recv() => {
                if let Some(request) = waiting.remove(&search) {
                    let paths: Vec<_> = result.payload["hits"].as_array().into_iter().flatten().map(|h| &h["path"]).collect();
                    reply(&client, &request, "conformance:search.result", json!({ "paths": paths })).await?;
                }
            }
        }
    }
    Ok(())
}

async fn reply(
    client: &BrokClient,
    request: &Event,
    topic: &str,
    payload: serde_json::Value,
) -> Result<(), Box<dyn std::error::Error>> {
    client.publish(Event::new(Topic::new(topic)?, payload).in_reply_to(request)).await?;
    Ok(())
}
