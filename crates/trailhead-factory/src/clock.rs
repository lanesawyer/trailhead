//! The factory's clock, shared by the control plane and the testkit so paused-clock tests agree
//! with it.

/// The unix time, following tokio's clock so a test that pauses and advances it moves the time too.
/// Unpaused, tokio's clock is the real one and this is the wall clock.
pub fn unix_now() -> i64 {
    let wall = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as i128);
    let tokio_now = tokio::time::Instant::now().into_std();
    let real_now = std::time::Instant::now();
    // The skew is summed in nanoseconds and floored once: truncating the wall time and the skew to whole seconds
    // apiece let the result wobble by a second while the clock was paused.
    let skew = if tokio_now >= real_now {
        (tokio_now - real_now).as_nanos() as i128
    } else {
        -((real_now - tokio_now).as_nanos() as i128)
    };
    (wall + skew).div_euclid(1_000_000_000) as i64
}

#[cfg(test)]
mod tests {
    use super::unix_now;

    #[test]
    fn unpaused_it_is_the_wall_clock() {
        let wall = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        assert!((unix_now() - wall).abs() <= 1);
    }

    #[tokio::test(start_paused = true)]
    async fn paused_it_holds_still_however_long_the_wall_clock_runs() {
        let before = unix_now();
        for _ in 0..30 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            assert_eq!(unix_now(), before);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn paused_it_follows_the_tokio_clock() {
        let before = unix_now();
        tokio::time::advance(std::time::Duration::from_secs(3600)).await;
        let moved = unix_now() - before;
        assert!((moved - 3600).abs() <= 1, "moved by {moved}s");
    }
}
