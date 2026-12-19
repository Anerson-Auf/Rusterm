use super::*;
use rusterm_session::{DisconnectReason, SessionState};

#[test]
fn batches_preserve_control_events_and_both_limits() {
    let mut pending = None;
    let mut input = (0..100).map(|i| Event::Output(Bytes::from(vec![i])));
    let packets = output_batch(Bytes::from_static(b"-"), || input.next(), &mut pending);
    assert_eq!(packets.len(), BATCH_PACKETS);
    assert!(pending.is_none());
    assert!(matches!(input.next(), Some(Event::Output(b)) if b[0] == 31));

    let mut input = [
        Event::Output(Bytes::from(vec![0; BATCH_BYTES + 3])),
        Event::Output(Bytes::from_static(b"done")),
        Event::State(SessionState::Disconnected(DisconnectReason::TransportLost)),
        Event::Progress(rusterm_session::Progress::Waiting),
    ]
    .into_iter();
    let packets = output_batch(Bytes::from_static(b"test"), || input.next(), &mut pending);
    assert_eq!(packets.iter().map(Bytes::len).sum::<usize>(), BATCH_BYTES);
    let Some(Event::Output(tail)) = pending.take() else {
        panic!()
    };
    assert_eq!(tail.len(), 7);
    let packets = output_batch(tail, || input.next(), &mut pending);
    let worker = Worker::new(Screen::default());
    worker.parse(packets, true);
    assert!(worker.runs(true).iter().any(|r| r.text == "done"));
    assert!(matches!(
        pending,
        Some(Event::State(SessionState::Disconnected(
            DisconnectReason::TransportLost
        )))
    ));
    assert!(matches!(
        input.next(),
        Some(Event::Progress(rusterm_session::Progress::Waiting))
    ));
}

fn check_frame(worker: &Worker, focused: bool, rows: &mut Vec<Vec<Run>>) {
    rows.resize_with(worker.size().rows.into(), Vec::new);
    for (i, update) in worker.snapshot(focused, false) {
        rows[i] = update;
    }
    assert!(rows.iter().flatten().eq(worker.runs(focused).iter()));
    assert!(worker.snapshot(focused, false).is_empty());
}

#[test]
fn hidden_tabs_parse_split_utf8_and_answer_queries_without_building_rows() {
    let worker = Worker::new(Screen::default());
    let parser = worker.clone();
    let reply = std::thread::spawn(move || {
        let mut bytes = vec![0; 4095];
        bytes.extend("界🙂e\u{301}".as_bytes());
        bytes.extend(b"\x1b[6");
        let mut reply = parser.parse(vec![bytes.into(), Bytes::from_static(b"n\x1b[5")], false);
        reply.extend(parser.parse(vec![Bytes::from_static(b"n")], false));
        reply
    })
    .join()
    .unwrap();
    assert_eq!(reply, b"\x1b[1;6R\x1b[0n");
    assert!(worker.0.lock().unwrap().rows.is_empty());
    let mut rows = Vec::new();
    check_frame(&worker, true, &mut rows);
    let text: String = rows[0].iter().map(|run| run.text.as_str()).collect();
    assert_eq!(text.trim(), "界🙂e\u{301}");
}

#[test]
fn coalesced_rows_match_a_full_frame_after_erase_resize_and_reconnect() {
    let worker = Worker::new(Screen::default());
    let mut rows = Vec::new();
    check_frame(&worker, true, &mut rows);
    let parser = worker.clone();
    std::thread::spawn(move || {
        for i in 1..=500 {
            let line = format!("\x1b[{};1Hline {i}", i % 30 + 1);
            parser.parse(vec![line.into()], true);
        }
        parser.parse(vec![Bytes::from_static(b"\x1b[2;1H\x1b[2K")], true);
    })
    .join()
    .unwrap();
    assert_eq!(worker.0.lock().unwrap().rows.len(), 30);
    check_frame(&worker, false, &mut rows);
    assert!(rows[1].iter().all(|r| r.text.trim().is_empty()));
    worker.parse(vec![Bytes::from_static(b"\x1b[20;10Hold")], true);
    worker.with(|s| s.resize(GridSize { rows: 4, cols: 12 }));
    check_frame(&worker, true, &mut rows);
    worker.parse(vec![Bytes::from_static(b"old shell")], true);
    worker.with(Screen::new_shell);
    worker.parse(vec![Bytes::from_static(b"ready")], false);
    check_frame(&worker, false, &mut rows);
    assert!(rows[0].iter().any(|r| r.text == "ready"));
}
