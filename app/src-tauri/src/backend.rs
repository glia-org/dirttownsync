//! The one place that decides which backend the app runs on.

use std::sync::Arc;

use dts_api::{Backend, EventSink};

/// The real engine (a normal start, no `DTS_MOCK`). `DTS_DATA_DIR`, `DTS_GAME_DIR` and `DTS_STEAM_DIR`
/// override the defaults. Must run inside the Tauri async runtime.
pub async fn make_backend(sink: Arc<dyn EventSink>) -> Result<Arc<dyn Backend>, String> {
    let cfg = dts_core::EngineConfig::from_env(env!("CARGO_PKG_VERSION"));
    let connectors: Vec<Arc<dyn dts_api::Connector>> = vec![
        Arc::new(dts_core::FolderConnector),
        Arc::new(dts_store_cloudflare::CloudflareConnector::new()),
    ];
    let engine = dts_core::Engine::new(cfg, connectors, sink).await?;
    engine.start();
    let backend: Arc<dyn Backend> = engine.clone();
    Ok(backend)
}

#[cfg(test)]
mod tests {
    use super::*;
    use dts_api::{AppState, Notice, Progress};

    struct NullSink;
    impl EventSink for NullSink {
        fn state(&self, _: &AppState) {}
        fn notice(&self, _: &Notice) {}
        fn progress(&self, _: &Progress) {}
    }

    /// Dumps the real engine's state to the file named by `DTS_DUMP_STATE` (reads the real game folder, writes only
    /// into `DTS_DATA_DIR`). Run by hand: `DTS_DATA_DIR=<fresh folder> DTS_DUMP_STATE=<file> cargo test dump_real_state -- --ignored`.
    #[tokio::test]
    #[ignore]
    async fn dump_real_state() {
        let out = std::env::var("DTS_DUMP_STATE").expect("DTS_DUMP_STATE");
        let backend = make_backend(Arc::new(NullSink)).await.expect("engine starts");
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        let state = backend.get_state().await;
        std::fs::write(out, serde_json::to_string_pretty(&state).unwrap()).unwrap();
    }
}
