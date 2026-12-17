use super::*;
use std::time::{Duration, Instant};

fn wait(state: &mut State) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while state.busy() {
        assert!(Instant::now() < deadline, "worker did not finish");
        state.poll();
        thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn cancel_does_not_replace_the_original_job_or_leave_stale_progress() {
    let mut state = State::new(None);
    let (release, gate) = mpsc::channel();
    state.start(Key::RunningPack, true, move |stop, update| {
        update(Update {
            percent: Some(50),
            output: "partial".into(),
        });
        gate.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(stop.load(Ordering::Relaxed));
        Err("cancelled".into())
    });
    state.run(Action::Unmount);
    assert_eq!(state.status, Status::Running(Key::RunningPack));
    state.cancel();
    assert_eq!(state.status, Status::Cancelling);
    release.send(()).unwrap();
    wait(&mut state);
    assert_eq!(state.status, Status::Cancelled);
    assert_eq!(state.percent, None);
    assert_eq!(state.output, "cancelled");
}

#[test]
fn only_successful_publication_replaces_the_selected_image() {
    let mut state = State::new(Some("original.dwarfs".into()));
    assert_eq!(state.page, Page::Inspect);
    *state.field_mut(Field::Level) = "10".into();
    state.run(Action::Pack);
    assert_eq!(state.status, Status::Failed);
    assert!(!state.busy());
    assert_eq!(state.field(Field::Image), "original.dwarfs");
    state.start(Key::RunningPack, true, |_, _| {
        Ok(Finished::Report(Report {
            partial: false,
            image: Some("new.dwarfs".into()),
            output: "done".into(),
        }))
    });
    wait(&mut state);
    assert_eq!(state.status, Status::Done);
    assert_eq!(state.field(Field::Image), "new.dwarfs");
}

#[test]
fn worker_uses_the_language_at_launch_even_after_the_user_switches_language() {
    let mut state = State::new(None);
    state.language = Language::German;
    state.start(Key::RunningInspect, false, |_, _| {
        Err(locale::message(Key::EmptyImage).into())
    });
    state.language = Language::Russian;
    state.cancel();
    assert!(!state.cancellable());
    wait(&mut state);
    assert_eq!(state.status, Status::Failed);
    assert_eq!(state.output, Language::German.text(Key::EmptyImage));
}

#[test]
fn shutdown_does_not_wait_forever_for_uninterruptible_io() {
    let mut state = State::new(None);
    let (release, gate) = mpsc::channel();
    let (tx, rx) = mpsc::channel();
    state.start(Key::RunningInspect, true, move |stop, _| {
        let _ = gate.recv_timeout(Duration::from_secs(5));
        tx.send(stop.load(Ordering::Relaxed)).unwrap();
        Ok(Finished::Dismissed)
    });
    let start = Instant::now();
    drop(state);
    let _ = release.send(());
    assert!(start.elapsed() < Duration::from_secs(3));
    assert!(rx.recv_timeout(Duration::from_secs(2)).unwrap());
}
