use super::*;

#[tokio::test]
async fn every_protocol_is_answered_with_thinking_and_the_words() {
    let model = start().await.unwrap();
    let http = reqwest::Client::new();
    for path in ["/v1/messages", "/v1/responses", "/v1/chat/completions"] {
        for stream in [true, false] {
            let body = json!({"model": "stub", "stream": stream});
            let url = format!("{}{path}", model.url);
            let answer = http.post(url).json(&body).send().await.unwrap();
            let answer = answer.text().await.unwrap();
            assert!(answer.contains(TEXT), "{path} {stream}: {answer}");
        }
    }
}

#[tokio::test]
async fn an_offered_command_tool_is_called_and_only_its_output_counts() {
    let http = reqwest::Client::new();
    for (path, tool, results) in [
        ("/v1/messages", "Bash", "messages"),
        ("/v1/responses", "exec", "input"),
    ] {
        let model = start().await.unwrap();
        let url = format!("{}{path}", model.url);
        let tools = json!([{ "name": tool }]);
        let ask = async |body: Value| {
            let answer = http.post(&url).json(&body).send().await.unwrap();
            answer.text().await.unwrap()
        };
        let called = ask(json!({ "tools": tools })).await;
        assert!(called.contains(tool) && !called.contains(TEXT), "{called}");
        let returned = |output: &str| {
            let result = match results {
                "messages" => json!({"role": "user",
                    "content": [{"type": "tool_result", "content": output}]}),
                _ => json!({"type": "custom_tool_call_output", "output": output}),
            };
            json!({ "tools": tools, results: [result] })
        };
        // A command that could not be run answers too, and is no run.
        assert!(
            ask(returned("host executable was not found"))
                .await
                .contains(TEXT)
        );
        assert!(!model.ran(), "{path}");
        assert!(ask(returned(PRINTED)).await.contains(TEXT));
        assert!(model.ran(), "{path}");
    }
}
