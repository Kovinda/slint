// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0
use slint::{ComponentHandle, Image, PhysicalPosition, SharedPixelBuffer, Timer, TimerMode};
use slint_shared_elements::{CoverMask, Frame, Options, Side, Transition};
use std::{
    cell::{Cell, RefCell},
    io::Read,
    process::{Child, Command, Stdio},
    rc::Rc,
    sync::mpsc::{Receiver, sync_channel},
    time::{Duration, Instant},
};

slint::slint! {
    #[edition = "1.19"]
    export { Panel } from "../demo.slint";
}

struct Video(Child, Receiver<Vec<u8>>);
impl Video {
    fn new(path: &str) -> std::io::Result<Self> {
        let mut process = Command::new("ffmpeg");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            process.creation_flags(0x08000000);
        }
        let mut child = process
            .args([
                "-v",
                "error",
                "-nostdin",
                "-stream_loop",
                "-1",
                "-i",
                path,
                "-an",
                "-vf",
                "fps=30,scale=512:288",
                "-pix_fmt",
                "rgba",
                "-f",
                "rawvideo",
                "pipe:1",
            ])
            .stdout(Stdio::piped())
            .spawn()?;
        let mut pipe =
            child.stdout.take().ok_or_else(|| std::io::Error::other("Missing decoder pipe"))?;
        let (tx, rx) = sync_channel(3);
        std::thread::spawn(move || {
            loop {
                let mut bytes = vec![0; 512 * 288 * 4];
                if pipe.read_exact(&mut bytes).is_err() || tx.send(bytes).is_err() {
                    break;
                }
            }
        });
        Ok(Self(child, rx))
    }
}
impl Drop for Video {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

// Leave the desktop underneath a staged, transparent popup usable.
fn stage_popup(ui: &Panel, interactive: bool) {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::*};
        let handle = ui.window().window_handle();
        let Ok(handle) = handle.window_handle() else { return };
        let RawWindowHandle::Win32(native) = handle.as_raw() else { return };
        let h = HWND(native.hwnd.get() as *mut _);
        // SAFETY: this UI thread owns the sample popup and only changes its input policy.
        unsafe {
            let style = GetWindowLongPtrW(h, GWL_EXSTYLE);
            let flags = (WS_EX_LAYERED | WS_EX_TRANSPARENT).0 as isize;
            SetWindowLongPtrW(
                h,
                GWL_EXSTYLE,
                if interactive { style & !flags } else { style | flags },
            );
            if !interactive {
                let _ = SetLayeredWindowAttributes(h, Default::default(), 255, LWA_ALPHA);
            }
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().collect();
    let flag = |name: &str| args.iter().any(|s| s == name);
    let script = flag("--script");
    let stress = flag("--stress");
    let loss = flag("--loss");
    let destroy = flag("--destroy");
    let clip =
        args.windows(2).find(|pair| pair[0] == "--video").map(|v| Video::new(&v[1])).transpose()?;
    let calendar = clip.is_none();
    let bar = Panel::new()?;
    let popup = Panel::new()?;
    #[cfg(all(windows, feature = "gl-probe"))]
    i_slint_renderer_skia::transition_probe::start(
        bar.window(),
        popup.window(),
        flag("--force-gl-loss"),
    );
    #[cfg(not(all(windows, feature = "gl-probe")))]
    if flag("--force-gl-loss") {
        return Err("Use --features gl-probe on Windows".into());
    }
    popup.set_large(true);
    let masked = flag("--mask") && !calendar;
    popup.set_masked(masked);
    bar.set_paint(true);
    bar.set_cropped(flag("--crop"));
    for (ui, x, y) in [(&bar, 320, 160), (&popup, 365, 328)] {
        ui.set_calendar(calendar);
        ui.window().set_position(PhysicalPosition::new(x, y));
        ui.on_quit(|| {
            let _ = slint::quit_event_loop();
        });
        ui.show()?;
    }
    let staged = popup.as_weak();
    Timer::single_shot(Duration::from_millis(180), move || {
        if let Some(ui) = staged.upgrade() {
            stage_popup(&ui, false)
        }
    });
    if flag("--warm") {
        let pair = (bar.as_weak(), popup.as_weak());
        Timer::single_shot(Duration::from_millis(400), move || {
            if let (Some(a), Some(b)) = (pair.0.upgrade(), pair.1.upgrade()) {
                println!("prewarm {:?}", Transition::prewarm(a.window(), b.window(), "art"));
            }
        });
    }
    let active = Rc::new(RefCell::new(None::<Transition>));
    let completed = Rc::new(Cell::new(0usize));
    let failed = Rc::new(Cell::new(0usize));
    let clock = Instant::now();
    let serial = Rc::new(Cell::new(0u64));
    for panel in [&bar, &popup] {
        let pair = (bar.as_weak(), popup.as_weak());
        let current = active.clone();
        let count = completed.clone();
        let errors = failed.clone();
        let seq = serial.clone();
        panel.on_toggle(move || {
            if let Some(t) = current.borrow().as_ref().filter(|t| t.active()) {
                println!("reverse {}", clock.elapsed().as_millis());
                t.reverse();
                return;
            }
            let (Some(a), Some(b)) = (pair.0.upgrade(), pair.1.upgrade()) else { return };
            let opening = a.get_paint();
            let (from, to) = if opening { (&a, &b) } else { (&b, &a) };
            let mut opts = Options::new("art");
            opts.companion =
                Some(("shell", if opening { Side::Destination } else { Side::Source }));
            if masked {
                let small = CoverMask::opaque();
                let large = CoverMask {
                    focus_x: 0.65,
                    fade_bottom: 0.45,
                    shade: 0.65,
                    ..CoverMask::opaque()
                };
                opts.masks = Some(if opening { (small, large) } else { (large, small) });
                opts.foreground =
                    Some(("controls", if opening { Side::Destination } else { Side::Source }));
            }
            let pair = (a.as_weak(), b.as_weak());
            let count = count.clone();
            let fails = errors.clone();
            let live = (!calendar).then(|| Frame {
                generation: 1,
                sequence: seq.get(),
                image: from.get_frame(),
            });
            let first = seq.get();
            let seq = seq.clone();
            println!("begin {} opening={opening}", clock.elapsed().as_millis());
            #[cfg(windows)]
            if loss && clock.elapsed().as_millis() > 6000 {
                i_slint_core::window::WindowInner::from_pub(to.window())
                    .transition_capable
                    .set(false);
            }
            let transition =
                Transition::begin(from.window(), to.window(), opts, live, move |outcome| {
                    let expanded = (outcome.side == Side::Destination) == opening;
                    if let Some(ui) = pair.0.upgrade() {
                        ui.set_paint(!expanded)
                    }
                    if let Some(ui) = pair.1.upgrade() {
                        stage_popup(&ui, expanded);
                        ui.set_paint(expanded)
                    }
                    count.set(count.get() + 1);
                    if outcome.error.is_some() {
                        fails.set(fails.get() + 1)
                    }
                    println!(
                        "settle {} {outcome:?} frames={}",
                        clock.elapsed().as_millis(),
                        seq.get() - first
                    );
                });
            match transition {
                Ok(t) => {
                    stage_popup(&b, false);
                    to.set_paint(true);
                    current.replace(Some(t));
                }
                Err(e) => {
                    errors.set(errors.get() + 1);
                    println!("fallback {e:?}");
                    a.set_paint(!opening);
                    stage_popup(&b, opening);
                    b.set_paint(opening);
                }
            }
        });
    }
    let video_timer = Timer::default();
    let pause = Rc::new(Cell::new(false));
    if let Some(video) = clip {
        let a = bar.as_weak();
        let b = popup.as_weak();
        let current = active.clone();
        let paused = pause.clone();
        let seq = serial.clone();
        video_timer.start(TimerMode::Repeated, Duration::from_micros(33333), move || {
            if paused.get() {
                return;
            }
            let Ok(bytes) = video.1.try_recv() else { return };
            let image = Image::from_rgba8(SharedPixelBuffer::clone_from_slice(&bytes, 512, 288));
            seq.set(seq.get() + 1);
            if let Some(ui) = a.upgrade() {
                ui.set_frame(image.clone())
            }
            if let Some(ui) = b.upgrade() {
                ui.set_frame(image.clone())
            }
            if let Some(t) = current.borrow().as_ref() {
                t.update(Frame { generation: 1, sequence: seq.get(), image });
            }
        });
    }
    if script || stress || loss {
        let steps = if loss {
            vec![900, 2600, 4300, 6200]
        } else if stress {
            vec![900, 1950, 3000, 4050, 5100, 6200]
        } else {
            vec![900, 2850, 4300, 4460, 5350, 6900]
        };
        for ms in steps {
            let ui = bar.as_weak();
            Timer::single_shot(Duration::from_millis(ms), move || {
                if let Some(ui) = ui.upgrade() {
                    ui.invoke_toggle()
                }
            });
        }
        if loss {
            // Exercise real hide/show and event-driven DPI cancellation, then
            // simulate a duplicate and an unavailable renderer.
            #[cfg(windows)]
            for ms in [1100, 1900, 2750, 3650, 4450, 6100, 6750] {
                let ui = popup.as_weak();
                let a = bar.as_weak();
                Timer::single_shot(Duration::from_millis(ms), move || {
                    let (Some(ui), Some(a)) = (ui.upgrade(), a.upgrade()) else { return };
                    let window = ui.window();
                    let inner = i_slint_core::window::WindowInner::from_pub(window);
                    match ms {
                        1100 => {
                            let _ = ui.hide();
                        }
                        1900 => {
                            let _ = ui.show();
                        }
                        2750 | 3650 => {
                            let scale_factor =
                                a.window().scale_factor() + if ms == 2750 { 0.25 } else { 0. };
                            window.dispatch_event(
                                slint::platform::WindowEvent::ScaleFactorChanged { scale_factor },
                            );
                        }
                        4450 => {
                            ui.set_duplicate(true);
                        }
                        6100 => {
                            ui.set_duplicate(false);
                            inner.transition_capable.set(false);
                        }
                        6750 => {
                            window.request_redraw();
                        }
                        _ => {}
                    }
                });
            }
        }
        if stress {
            for ms in [1050, 1300, 2100, 3150, 4200, 5250] {
                let current = active.clone();
                let paused = pause.clone();
                let ui = popup.as_weak();
                Timer::single_shot(Duration::from_millis(ms), move || {
                    if let Some(t) = current.borrow().as_ref() {
                        match ms {
                            1050 => paused.set(true),
                            1300 => paused.set(false),
                            2100 => t.cancel(),
                            3150 => {
                                t.update(Frame {
                                    generation: 2,
                                    sequence: 0,
                                    image: Image::default(),
                                });
                            }
                            4200 => {
                                if let Some(ui) = ui.upgrade() {
                                    ui.window().set_position(PhysicalPosition::new(390, 330))
                                }
                            }
                            5250 => {
                                if let Some(ui) = ui.upgrade() {
                                    ui.set_duplicate(true)
                                }
                            }
                            _ => {}
                        }
                    }
                });
            }
            let ui = popup.as_weak();
            Timer::single_shot(Duration::from_millis(6000), move || {
                if let Some(ui) = ui.upgrade() {
                    ui.set_duplicate(false)
                }
            });
        }
        if loss {
            let ui = popup.as_weak();
            let a = bar.as_weak();
            Timer::single_shot(Duration::from_millis(6120), move || {
                if let (Some(p), Some(a)) = (ui.upgrade(), a.upgrade()) {
                    let mut opts = Options::new("art");
                    opts.reduced_motion = true;
                    assert!(matches!(
                        Transition::begin(a.window(), p.window(), opts, None, |_| {}),
                        Err(slint_shared_elements::Error::Disabled)
                    ));
                }
            });
        }
        Timer::single_shot(Duration::from_secs(8), || {
            let _ = slint::quit_event_loop();
        });
    }
    let popup = Rc::new(RefCell::new(Some(popup)));
    if destroy {
        let ui = bar.as_weak();
        Timer::single_shot(Duration::from_millis(1500), move || {
            if let Some(ui) = ui.upgrade() {
                ui.invoke_toggle()
            }
        });
        let slot = popup.clone();
        Timer::single_shot(Duration::from_millis(1740), move || {
            if let Some(panel) = slot.take() {
                let _ = panel.hide();
            }
        });
        Timer::single_shot(Duration::from_secs(4), || {
            let _ = slint::quit_event_loop();
        });
    }
    slint::run_event_loop_until_quit()?;
    video_timer.stop();
    active.take();
    Transition::release_idle();
    #[cfg(all(windows, feature = "gl-probe"))]
    if !i_slint_renderer_skia::transition_probe::finish(!calendar) {
        return Err("GL probe did not verify the requested path".into());
    }
    if let Some(ui) = popup.take() {
        ui.hide()?;
    }
    bar.hide()?;
    println!("completed={} failures={} frames={}", completed.get(), failed.get(), serial.get());
    if destroy && (completed.get() != 1 || failed.get() != 1 || !bar.get_paint()) {
        return Err("Lost destination did not restore the source".into());
    }
    if loss && (failed.get() != 4 || completed.get() != 3) {
        return Err("Expected hide, DPI, duplicate and unsupported fallbacks".into());
    }
    if stress && (completed.get() != 6 || failed.get() != if calendar { 3 } else { 4 }) {
        return Err("Unexpected interruption sequence".into());
    }
    if script
        && !stress
        && !loss
        && (completed.get() != 5 || failed.get() != 0 || (!calendar && serial.get() < 100))
    {
        return Err("Flight validation failed".into());
    }
    Ok(())
}
