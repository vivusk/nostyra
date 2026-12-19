//! Bound platform authorization, which may wait indefinitely for Google Play services.

use cloud_sync::{CloudError, RequestBudget};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc, OnceLock,
};

pub fn process_limiter() -> Arc<AtomicBool> {
    static LIMITER: OnceLock<Arc<AtomicBool>> = OnceLock::new();
    LIMITER
        .get_or_init(|| Arc::new(AtomicBool::new(false)))
        .clone()
}

pub fn run<T: Send + 'static>(
    in_flight: &Arc<AtomicBool>,
    budget: RequestBudget,
    task: impl FnOnce(Arc<AtomicBool>) -> Result<T, CloudError> + Send + 'static,
) -> Result<T, CloudError> {
    let wait = budget.request_timeout()?;
    if in_flight
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err(CloudError::Offline);
    }
    let busy = in_flight.clone();
    let cancelled = Arc::new(AtomicBool::new(false));
    let task_cancelled = cancelled.clone();
    let (sender, receiver) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        struct Clear(Arc<AtomicBool>);
        impl Drop for Clear {
            fn drop(&mut self) {
                self.0.store(false, Ordering::SeqCst);
            }
        }
        let _clear = Clear(busy);
        let _ = sender.send(task(task_cancelled));
    });
    let result = receiver.recv_timeout(wait).map_err(|_| {
        cancelled.store(true, Ordering::SeqCst);
        CloudError::Offline
    })?;
    budget.request_timeout()?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn timeout_drops_late_result_and_releases_waiter() {
        let busy = Arc::new(AtomicBool::new(false));
        let (release, waiting) = mpsc::channel();
        let budget = RequestBudget {
            timeout: Duration::from_millis(25),
            deadline: Some(Instant::now() + Duration::from_millis(25)),
        };
        assert!(matches!(
            run(&busy, budget, move |_| {
                waiting.recv().unwrap();
                Ok(7)
            }),
            Err(CloudError::Offline)
        ));
        assert!(matches!(
            run(&busy, RequestBudget::BACKGROUND, |_| Ok(8)),
            Err(CloudError::Offline)
        ));
        release.send(()).unwrap();
        for _ in 0..100 {
            if !busy.load(Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(run(&busy, RequestBudget::BACKGROUND, |_| Ok(8)).unwrap(), 8);
    }

    #[test]
    fn separate_provider_handles_share_one_limiter() {
        let first = process_limiter();
        let second = process_limiter();
        let (release, waiting) = mpsc::channel();
        let budget = RequestBudget {
            timeout: Duration::from_millis(25),
            deadline: Some(Instant::now() + Duration::from_millis(25)),
        };
        assert!(run(&first, budget, move |_| {
            waiting.recv().unwrap();
            Ok(())
        })
        .is_err());
        for _ in 0..5 {
            assert!(run(&second, RequestBudget::BACKGROUND, |_| Ok(())).is_err());
        }
        release.send(()).unwrap();
        for _ in 0..100 {
            if !first.load(Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(run(&second, RequestBudget::BACKGROUND, |_| Ok(())).is_ok());
    }
}
