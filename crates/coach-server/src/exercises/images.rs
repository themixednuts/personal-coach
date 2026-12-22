//! Exercise photos, fetched from the pinned upstream commit on first request and cached as
//! `<media dir>/exercise-images/<upstream path>`. Cached files are never refreshed: the
//! commit is pinned, so the content can't change.

use std::{
    collections::HashMap,
    future::Future,
    path::PathBuf,
    sync::Mutex,
    time::{Duration, Instant},
};

use tokio::task::spawn_blocking;
use uuid::Uuid;

use super::free_exercise_db::{image_source_url, valid_image_path};

const MAX_BYTES: u64 = 2 * 1024 * 1024;
/// After a failed fetch (usually offline), answer 404 without retrying for this long.
const RETRY_AFTER: Duration = Duration::from_secs(60);

pub trait ImageFetcher: Send + Sync + 'static {
    fn fetch(&self, url: String) -> impl Future<Output = Result<Vec<u8>, String>> + Send;
}

pub struct ImageCache<F> {
    dir: PathBuf,
    fetcher: F,
    failures: Mutex<HashMap<String, Instant>>,
}

impl<F: ImageFetcher> ImageCache<F> {
    pub fn new(dir: PathBuf, fetcher: F) -> Self {
        Self {
            dir,
            fetcher,
            failures: Mutex::default(),
        }
    }

    pub fn path_for(&self, upstream: &str) -> Option<PathBuf> {
        let (folder, file) = upstream.split_once('/')?;
        valid_image_path(upstream).then(|| self.dir.join(folder).join(file))
    }

    /// The cached image, or a fresh copy from upstream. `None` when neither is available.
    pub async fn get(&self, upstream: &str) -> Option<Vec<u8>> {
        let path = self.path_for(upstream)?;
        if let Ok(bytes) = tokio::fs::read(&path).await {
            return Some(bytes);
        }
        if self.failed_recently(upstream) {
            return None;
        }
        let url = image_source_url(upstream);
        let fetched = match self.fetcher.fetch(url.clone()).await {
            Ok(bytes) if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) => Ok(bytes),
            Ok(_) => Err("not a JPEG".to_owned()),
            Err(error) => Err(error),
        };
        match fetched {
            Ok(bytes) => {
                if let Err(error) = store(&path, &bytes).await {
                    eprintln!("Couldn't cache {}: {error}", path.display());
                }
                Some(bytes)
            }
            Err(error) => {
                eprintln!("Exercise image {url} unavailable: {error}");
                self.lock_failures()
                    .insert(upstream.to_owned(), Instant::now());
                None
            }
        }
    }

    fn failed_recently(&self, upstream: &str) -> bool {
        let mut failures = self.lock_failures();
        failures.retain(|_, at| at.elapsed() < RETRY_AFTER);
        failures.contains_key(upstream)
    }

    fn lock_failures(&self) -> std::sync::MutexGuard<'_, HashMap<String, Instant>> {
        self.failures
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Writes beside the target, then renames, so a reader never sees a partial file.
async fn store(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let partial = path.with_extension(format!("{}.part", Uuid::new_v4()));
    tokio::fs::write(&partial, bytes).await?;
    let placed = tokio::fs::rename(&partial, path).await;
    if placed.is_err() {
        let _ = tokio::fs::remove_file(&partial).await;
    }
    placed
}

/// HTTPS fetch from the upstream repository.
pub struct Upstream {
    agent: ureq::Agent,
}

impl Default for Upstream {
    fn default() -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(10)))
            .build();
        Self {
            agent: config.into(),
        }
    }
}

impl ImageFetcher for Upstream {
    fn fetch(&self, url: String) -> impl Future<Output = Result<Vec<u8>, String>> + Send {
        let agent = self.agent.clone();
        async move {
            spawn_blocking(move || {
                agent
                    .get(&url)
                    .call()
                    .map_err(|error| error.to_string())?
                    .body_mut()
                    .with_config()
                    .limit(MAX_BYTES)
                    .read_to_vec()
                    .map_err(|error| error.to_string())
            })
            .await
            .map_err(|error| error.to_string())?
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    use super::*;

    const JPEG: &[u8] = b"\xFF\xD8\xFF\xE0 fake jpeg";

    #[derive(Clone, Default)]
    struct Fake {
        calls: Arc<Mutex<Vec<String>>>,
        offline: Arc<AtomicUsize>,
    }

    impl ImageFetcher for Fake {
        async fn fetch(&self, url: String) -> Result<Vec<u8>, String> {
            self.calls.lock().unwrap().push(url);
            if self.offline.load(Ordering::SeqCst) > 0 {
                Err("offline".to_owned())
            } else {
                Ok(JPEG.to_vec())
            }
        }
    }

    fn temp_dir(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "coach-exercise-images-{name}-{}-{}",
            std::process::id(),
            jiff::Timestamp::now().as_nanosecond()
        ))
    }

    #[test]
    fn cache_paths_stay_inside_the_cache_directory() {
        let dir = temp_dir("paths").join("exercise-images");
        let cache = ImageCache::new(dir.clone(), Fake::default());

        assert_eq!(
            cache.path_for("Barbell_Squat/0.jpg"),
            Some(dir.join("Barbell_Squat").join("0.jpg"))
        );
        for bad in [
            "../secret/0.jpg",
            "Barbell_Squat/../../0.jpg",
            "Barbell_Squat/0.png",
            "Barbell_Squat/x.jpg",
            "Barbell Squat/0.jpg",
            "/0.jpg",
            "a/b/0.jpg",
            "C:/0.jpg",
        ] {
            assert_eq!(cache.path_for(bad), None, "{bad}");
        }
    }

    #[tokio::test]
    async fn first_request_fetches_the_pinned_url_and_later_ones_read_the_cache() {
        let root = temp_dir("fetch");
        let fake = Fake::default();
        let cache = ImageCache::new(root.join("exercise-images"), fake.clone());

        assert_eq!(cache.get("Barbell_Squat/1.jpg").await.unwrap(), JPEG);
        assert_eq!(cache.get("Barbell_Squat/1.jpg").await.unwrap(), JPEG);
        let calls = fake.calls.lock().unwrap().clone();
        assert_eq!(
            calls,
            [format!(
                "https://raw.githubusercontent.com/yuhonas/free-exercise-db/{}/exercises/Barbell_Squat/1.jpg",
                super::super::free_exercise_db::UPSTREAM_COMMIT
            )]
        );
        let stored = root.join("exercise-images/Barbell_Squat/1.jpg");
        assert_eq!(std::fs::read(&stored).unwrap(), JPEG);
        let leftovers: Vec<_> = std::fs::read_dir(stored.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(leftovers, ["1.jpg"]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn offline_without_a_cached_copy_is_none_and_is_not_retried_at_once() {
        let root = temp_dir("offline");
        let fake = Fake::default();
        fake.offline.store(1, Ordering::SeqCst);
        let cache = ImageCache::new(root.join("exercise-images"), fake.clone());

        assert!(cache.get("Pushups/0.jpg").await.is_none());
        assert!(cache.get("Pushups/0.jpg").await.is_none());
        assert_eq!(fake.calls.lock().unwrap().len(), 1);
        assert!(!root.join("exercise-images/Pushups/0.jpg").exists());

        // A cached copy is served even while offline.
        std::fs::create_dir_all(root.join("exercise-images/Pushups")).unwrap();
        std::fs::write(root.join("exercise-images/Pushups/1.jpg"), JPEG).unwrap();
        assert_eq!(cache.get("Pushups/1.jpg").await.unwrap(), JPEG);
        assert_eq!(fake.calls.lock().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn a_response_that_is_not_a_jpeg_is_not_cached() {
        struct Html;
        impl ImageFetcher for Html {
            async fn fetch(&self, _url: String) -> Result<Vec<u8>, String> {
                Ok(b"<html>rate limited</html>".to_vec())
            }
        }
        let root = temp_dir("html");
        let cache = ImageCache::new(root.join("exercise-images"), Html);

        assert!(cache.get("Superman/0.jpg").await.is_none());
        assert!(!root.join("exercise-images/Superman/0.jpg").exists());
        let _ = std::fs::remove_dir_all(root);
    }
}
