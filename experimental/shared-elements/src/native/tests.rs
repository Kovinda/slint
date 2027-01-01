// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0
use super::*;

#[test]
fn validate_mask_inputs() {
    assert!(CoverMask::opaque().valid());
    assert!(!CoverMask { focus_x: f32::NAN, ..CoverMask::opaque() }.valid());
    assert!(!CoverMask { opacity: -0.1, ..CoverMask::opaque() }.valid());
    assert!(!CoverMask { fade_bottom: 1.1, ..CoverMask::opaque() }.valid());
}

#[test]
fn stale_receipts_cannot_move_paint_ownership() {
    let receipt = Receipt { epoch: 7, stream: Some((12, 5)), progress: 1. };
    assert!(receipt.current(7, Phase::Landing));
    assert!(!receipt.current(8, Phase::Landing));
    assert!(!receipt.current(7, Phase::Done));
    assert!(receipt.matches(Some((12, 5))));
    assert!(!receipt.matches(Some((12, 6))));
    assert!(!receipt.matches(Some((13, 5))));
    assert!(!receipt.matches(None));
}

slint::slint! {
    #[edition = "1.19"]
    export { Panel } from "../demo.slint";
}

thread_local! {
    static GATE: Cell<Option<Phase>> = const { Cell::new(None) };
    static HELD: Cell<Option<Receipt>> = const { Cell::new(None) };
}

pub(super) fn hold(phase: Phase, receipt: Receipt) -> bool {
    if GATE.get() != Some(phase) {
        return false;
    }
    assert!(HELD.replace(Some(receipt)).is_none());
    true
}

fn suppressed(endpoint: &Endpoint) -> bool {
    let item = endpoint.item.upgrade().unwrap();
    item.downcast::<Layer>().unwrap().as_pin_ref().transition_suppressed()
}

#[test]
#[ignore = "requires an interactive Windows desktop and Skia OpenGL"]
fn delayed_swaps() {
    let bar = Panel::new().unwrap();
    let popup = Panel::new().unwrap();
    popup.set_large(true);
    popup.set_masked(true);
    let frame = |sequence| {
        let mut pixels = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(16, 16);
        pixels.make_mut_bytes().fill(255);
        pixels.make_mut_bytes()[0] = sequence as u8;
        Frame { generation: 1, sequence, image: Image::from_rgba8(pixels) }
    };
    for (panel, y) in [(&bar, 100), (&popup, 220)] {
        panel.window().set_position(PhysicalPosition::new(150, y));
        panel.set_frame(frame(1).image);
        panel.set_paint(true);
        panel.show().unwrap();
    }
    let outcome = Rc::new(Cell::new(None));
    let result = outcome.clone();
    let timer = Timer::default();
    let mut flight = None::<Transition>;
    let mut stage = 0;
    let mut stale = None;
    let mut held_epoch = 0;
    let ready = Rc::new(Cell::new(false));
    let start = std::time::Instant::now();
    timer.start(TimerMode::Repeated, Duration::from_millis(40), move || {
        assert!(start.elapsed() < Duration::from_secs(6), "stuck at {stage}");
        if flight.is_none() {
            if ![&bar, &popup]
                .iter()
                .all(|p| WindowInner::from_pub(p.window()).transition_capable.get())
            {
                return;
            }
            GATE.set(Some(Phase::Preparing));
            let done = result.clone();
            flight = Some(
                Transition::begin(
                    bar.window(),
                    popup.window(),
                    Options::new("art"),
                    Some(frame(1)),
                    move |o| assert!(done.replace(Some(o)).is_none()),
                )
                .unwrap(),
            );
            return;
        }
        let t = flight.as_ref().unwrap();
        let s = &t.0;
        if stage == 7 {
            // One timer interval later the host hasn't submitted another frame.
            assert_eq!(s.epoch.get(), held_epoch);
            assert!(HELD.take().is_none());
            assert!(!s.layer.borrow().as_ref().unwrap().window().has_active_animations());
            let ms = Duration::from_millis;
            assert_eq!(t.retarget(Side::Source, ms(380)), Some(ms(95)));
            assert_eq!(t.retarget(Side::Destination, ms(520)), Some(ms(390)));
            assert_eq!(s.layer.borrow().as_ref().unwrap().get_progress(), 0.25);
            assert!(t.drive(0.75));
            stage += 1;
            return;
        }
        let Some(receipt) = HELD.take() else { return };
        match stage {
            0 => {
                assert!(!t.drive(0.5));
                assert!(t.retarget(Side::Source, Duration::from_millis(380)).is_none());
                assert!(!suppressed(&s.from) && suppressed(&s.to));
                for panel in [&bar, &popup] {
                    panel.set_frame(frame(2).image);
                }
                assert!(t.update(frame(2)));
                assert!(!t.update(frame(1)));
                s.swapped(receipt);
                assert_eq!(s.phase.get(), Phase::Preparing);
                assert!(!suppressed(&s.from));
            }
            1 => {
                assert_eq!(receipt.stream, Some((1, 2)));
                GATE.set(Some(Phase::Suppressing));
                s.swapped(receipt);
                assert!(suppressed(&s.from) && suppressed(&s.to));
            }
            2 => {
                assert_eq!(s.phase.get(), Phase::Suppressing);
                assert_eq!(receipt.progress, 0.);
                GATE.set(Some(Phase::Landing));
                s.swapped(receipt);
            }
            3 => {
                assert!(suppressed(&s.from) && !suppressed(&s.to));
                for panel in [&bar, &popup] {
                    panel.set_frame(frame(3).image);
                }
                assert!(t.update(frame(3)));
                s.swapped(receipt);
                assert_eq!(s.phase.get(), Phase::Landing);
                assert!(result.get().is_none());
            }
            4 => {
                assert_eq!(receipt.stream, Some((1, 3)));
                stale = Some(receipt);
                t.reverse();
                s.swapped(receipt);
                assert_eq!(s.phase.get(), Phase::Suppressing);
                assert!(result.get().is_none());
            }
            5 => {
                assert!(!suppressed(&s.from) && suppressed(&s.to));
                s.swapped(stale.take().unwrap());
                assert!(t.active());
                s.swapped(receipt);
                t.cancel();
                assert!(!suppressed(&s.from) && !suppressed(&s.to));
                for panel in [&bar, &popup] {
                    assert!(
                        WindowInner::from_pub(panel.window()).transition_lease.borrow().is_none()
                    );
                }
                assert_eq!(result.take(), Some(Outcome { side: Side::Source, error: None }));
                GATE.set(Some(Phase::Flying));
                let done = result.clone();
                let signal = ready.clone();
                let mut opts = Options::new("art");
                opts.companion = Some(("shell", Side::Destination));
                opts.foreground = Some(("controls", Side::Destination));
                opts.masks = Some((
                    CoverMask::opaque(),
                    CoverMask {
                        fade_top: 0.15,
                        fade_bottom: 0.45,
                        opacity: 0.9,
                        shade: 0.65,
                        ..CoverMask::opaque()
                    },
                ));
                let driven = Transition::begin_driven(
                    bar.window(),
                    popup.window(),
                    opts,
                    Some(frame(3)),
                    move || assert!(!signal.replace(true)),
                    move |o| assert!(done.replace(Some(o)).is_none()),
                )
                .unwrap();
                assert!(driven.drive(0.125));
                assert!(driven.drive(0.25));
                assert!(!driven.drive(f32::NAN));
                assert!(!ready.get());
                flight = Some(driven);
            }
            6 => {
                assert!(ready.get());
                assert_eq!(s.layers.iter().flatten().count(), 2);
                assert!(s.layers.iter().flatten().all(|(e, _)| suppressed(e)));
                assert_eq!(receipt.progress, 0.25);
                held_epoch = receipt.epoch;
                s.swapped(receipt);
                assert!(t.drive(0.25));
            }
            8 => {
                assert_eq!(receipt.progress, 0.75);
                let ms = Duration::from_millis;
                assert_eq!(t.retarget(Side::Source, ms(380)), Some(ms(285)));
                s.swapped(receipt);
                assert_eq!(s.phase.get(), Phase::Flying);
                assert!(t.drive(0.5));
            }
            9 => {
                assert_eq!(receipt.progress, 0.5);
                assert_eq!(
                    t.retarget(Side::Destination, Duration::from_millis(520)),
                    Some(Duration::from_millis(260))
                );
                GATE.set(Some(Phase::Landing));
                assert!(t.drive(1.1));
            }
            10 => {
                assert_eq!(receipt.progress, 1.);
                assert!(!t.drive(0.9));
                t.reverse();
                s.swapped(receipt);
                assert!(t.drive(-0.1));
            }
            11 => {
                assert_eq!(receipt.progress, 0.);
                s.swapped(receipt);
                assert!(s.layers.iter().flatten().all(|(e, _)| !suppressed(e)));
                PARKED.with(|slot| {
                    let slot = slot.borrow();
                    let (layer, _) = slot.as_ref().unwrap();
                    assert!(!layer.get_masked() && !layer.get_with_foreground());
                    assert_eq!(layer.get_foreground(), Image::default());
                    assert_eq!(layer.get_companion(), Image::default());
                });
                assert!(!t.drive(0.5));
                GATE.set(None);
                Transition::release_idle();
                slint::quit_event_loop().unwrap();
            }
            _ => unreachable!(),
        }
        stage += 1;
    });
    slint::run_event_loop_until_quit().unwrap();
    assert_eq!(outcome.get(), Some(Outcome { side: Side::Source, error: None }));
}
