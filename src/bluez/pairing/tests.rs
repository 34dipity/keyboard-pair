use super::{Phase, Prompt};
use gio::glib::{prelude::*, variant::ObjectPath};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

#[derive(Clone, Copy, Debug)]
enum Event {
    Number(u32, u16),
    Legacy,
    OtherDevice,
    Invalid,
    Cancel,
    Release,
}

#[test]
fn code_entry_matches_every_four_event_history_in_the_display_model() {
    use Event::*;
    let target = ObjectPath::try_from("/keyboard").unwrap();
    let other = ObjectPath::try_from("/mouse").unwrap();
    let events = [
        Number(42, 0),
        Number(42, 5),
        Number(43, 1),
        Legacy,
        OtherDevice,
        Invalid,
        Cancel,
        Release,
    ];
    let requests = events.map(|event| match event {
        Number(n, entered) => ("DisplayPasskey", (&target, n, entered).to_variant()),
        Legacy => ("DisplayPinCode", (&target, "000042").to_variant()),
        OtherDevice => ("DisplayPasskey", (&other, 42u32, 0u16).to_variant()),
        Invalid => ("DisplayPasskey", (&target, 1_000_000u32, 0u16).to_variant()),
        Cancel => ("Cancel", ().to_variant()),
        Release => ("Release", ().to_variant()),
    });
    for active in [true, false] {
        for mut index in 0..events.len().pow(4) {
            let trace: [usize; 4] = std::array::from_fn(|_| {
                let step = index % events.len();
                index /= events.len();
                step
            });
            let history = trace.map(|i| events[i]);
            let shown = Rc::new(RefCell::new(None));
            let screen = shown.clone();
            let prompt = Prompt {
                phase: Cell::new(if active {
                    Phase::Pairing(None)
                } else {
                    Phase::Idle
                }),
                show: Box::new(move |code| {
                    *screen.borrow_mut() = code.map(|c| (c.digits().to_owned(), c.entered()));
                }),
            };
            let mut expected = None;
            for (step, request) in trace.into_iter().enumerate() {
                let (method, args) = &requests[request];
                let accepted = prompt.receive(&target, method, args);
                let past = &history[..step];
                let closed = !active || past.iter().any(|e| matches!(e, Cancel | Release));
                let first = past.iter().find(|e| matches!(e, Number(..) | Legacy));
                let valid = match history[step] {
                    Cancel | Release => {
                        expected = None;
                        true
                    }
                    Invalid | OtherDevice => false,
                    Legacy if !closed && first.is_none() => {
                        expected = Some(("000042".into(), None));
                        true
                    }
                    Number(n, count)
                        if !closed
                            && first.is_none_or(|e| matches!(e,Number(code,_) if *code==n)) =>
                    {
                        expected = Some((format!("{n:06}"), Some(count)));
                        true
                    }
                    _ => false,
                };
                assert_eq!(
                    accepted, valid,
                    "active={active}, step {step} of {history:?}"
                );
                assert_eq!(
                    *shown.borrow(),
                    expected,
                    "active={active}, step {step} of {history:?}"
                );
            }
        }
    }
}
