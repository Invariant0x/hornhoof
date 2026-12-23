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
