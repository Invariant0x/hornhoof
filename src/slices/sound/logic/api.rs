use axum::{Json, Router, routing::get};
use serde_json::{Value, json};

pub(super) fn router() -> Router {
    Router::new().route("/", get(playlist))
}

async fn playlist() -> Json<Value> {
    let tracks: Vec<&str> = serde_json::from_str(include_str!("../contract/tracks.json"))
        .expect("SyncWave track titles must be a JSON array of strings");
    Json(json!({"station": "SyncWave", "tracks": tracks}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn lists_the_bundled_tracks_in_playback_order() {
        let Json(result) = playlist().await;
        let tracks = result["tracks"].as_array().unwrap();
        assert_eq!(tracks.len(), 16);
        assert_eq!(tracks[0], "Neon Afterglow");
        assert_eq!(tracks[15], "Daybreak Decoder");
    }
}
