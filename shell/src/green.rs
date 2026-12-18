use crate::qdrant::{Qdrant, Result};
use facets_core::wait::{Decision, POLL_SECS, decide};
use std::time::{Duration, Instant};

/// Waits until the collection is green. Gives up after the maximum wait.
pub async fn wait_until_green(qdrant: &Qdrant, collection: &str) -> Result<()> {
    let start = Instant::now();
    loop {
        let status = qdrant.status(collection).await?;
        match decide(&status, start.elapsed().as_secs()) {
            Decision::Ready => return Ok(()),
            Decision::GiveUp => {
                return Err(format!("{collection} is still {status}, giving up").into());
            }
            Decision::KeepWaiting => tokio::time::sleep(Duration::from_secs(POLL_SECS)).await,
        }
    }
}
