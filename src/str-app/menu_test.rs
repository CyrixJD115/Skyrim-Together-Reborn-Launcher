//! Optional foreground-only test. Reduce events to counts immediately. No
//! global hooks, saved history, character text or interaction with Skyrim.
use super::{App, Message, Tab};
use iced::keyboard::key::{Code, Physical};
use iced::mouse::ScrollDelta;
use iced::{keyboard, mouse, window, Event, Subscription};
use std::time::{Duration, Instant};

const DURATION: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    keys: u32,
    repeats: u32,
    up: u32,
    down: u32,
}

#[derive(Default)]
pub enum Test {
    #[default]
    Idle,
    Running(Instant, Counts),
    Finished(Counts),
    Interrupted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    Toggle,
    Tick,
    Key { repeat: bool },
    ScrollUp,
    ScrollDown,
    LostFocus,
}

fn classify(event: Event) -> Option<Signal> {
    match event {
        Event::Window(window::Event::Unfocused) => Some(Signal::LostFocus),
        Event::Keyboard(keyboard::Event::KeyPressed {
            physical_key:
                Physical::Code(
                    Code::KeyW
                    | Code::KeyA
                    | Code::KeyS
                    | Code::KeyD
                    | Code::ArrowUp
                    | Code::ArrowDown
                    | Code::ArrowLeft
                    | Code::ArrowRight
                    | Code::PageUp
                    | Code::PageDown,
                ),
            repeat,
            ..
        }) => Some(Signal::Key { repeat }),
        Event::Mouse(mouse::Event::WheelScrolled {
            delta: ScrollDelta::Lines { y, .. } | ScrollDelta::Pixels { y, .. },
        }) if y != 0.0 => Some(if y > 0.0 {
            Signal::ScrollUp
        } else {
            Signal::ScrollDown
        }),
        _ => None,
    }
}

pub fn subscription(app: &App) -> Subscription<Message> {
    if app.tab != Tab::Client || !app.menu_test.running() {
        return Subscription::none();
    }
    Subscription::batch([
        iced::event::listen_with(|event, _, _| classify(event).map(Message::MenuTest)),
        iced::time::every(Duration::from_millis(200)).map(|_| Message::MenuTest(Signal::Tick)),
    ])
}

impl Test {
    pub fn running(&self) -> bool {
        matches!(self, Self::Running(..))
    }

    pub fn update(&mut self, signal: Signal, now: Instant) {
        if signal == Signal::Toggle {
            *self = if self.running() {
                Self::Idle
            } else {
                Self::Running(now, Counts::default())
            };
            return;
        }
        let Self::Running(start, counts) = self else {
            return;
        };
        if now.duration_since(*start) >= DURATION {
            *self = Self::Finished(*counts);
            return;
        }
        match signal {
            Signal::LostFocus => *self = Self::Interrupted,
            Signal::Key { repeat: true } => counts.repeats += 1,
            Signal::Key { repeat: false } => counts.keys += 1,
            Signal::ScrollUp => counts.up += 1,
            Signal::ScrollDown => counts.down += 1,
            Signal::Toggle | Signal::Tick => (),
        }
    }

    pub fn instructions(&self) -> String {
        match self {
            Self::Idle => "Menus moving on their own? Test for five seconds with the pointer here and your hands off the controls.".into(),
            Self::Running(start, _) => format!(
                "Keep this window active and leave the controls untouched. {} s remaining.",
                DURATION.as_secs().saturating_sub(start.elapsed().as_secs())
            ),
            Self::Interrupted => "Test stopped when the window lost focus. Run again with this window active.".into(),
            Self::Finished(c) => {
                let hint = if c.up + c.down > 0 && c.keys + c.repeats > 0 {
                    "The launcher saw both keys and scrolling. Quit remappers, then test each device separately."
                } else if c.up + c.down > 0 {
                    "Try another mouse or disable touchpad scrolling and retest."
                } else if c.keys + c.repeats > 0 {
                    "Check the arrow keys, WASD and Page Up/Down. Quit remappers and retest."
                } else {
                    "No menu movement reached the launcher. Disconnect controllers and compare the same submenu in Launch Skyrim and Launch Together."
                };
                format!("Navigation presses {}  ·  Repeats {}  ·  Scroll events up {}  ·  Down {}\n{hint}", c.keys, c.repeats, c.up, c.down)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::keyboard::{Key, Location, Modifiers};

    fn key(code: Code, repeat: bool) -> Event {
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Unidentified,
            modified_key: Key::Unidentified,
            physical_key: Physical::Code(code),
            location: Location::Standard,
            modifiers: Modifiers::empty(),
            text: None,
            repeat,
        })
    }

    #[test]
    fn filters_navigation_and_vertical_scroll_without_retaining_keys() {
        assert_eq!(
            classify(key(Code::ArrowDown, true)),
            Some(Signal::Key { repeat: true })
        );
        assert_eq!(
            classify(key(Code::KeyW, false)),
            Some(Signal::Key { repeat: false })
        );
        assert_eq!(classify(key(Code::KeyT, true)), None);
        let wheel = |delta| classify(Event::Mouse(mouse::Event::WheelScrolled { delta }));
        assert_eq!(
            wheel(ScrollDelta::Lines { x: 0., y: 1. }),
            Some(Signal::ScrollUp)
        );
        assert_eq!(
            wheel(ScrollDelta::Pixels { x: 0., y: -1. }),
            Some(Signal::ScrollDown)
        );
        assert_eq!(wheel(ScrollDelta::Pixels { x: 1., y: 0. }), None);
    }

    #[test]
    fn test_ends_at_deadline_even_if_timer_is_late() {
        let mut test = Test::default();
        let start = Instant::now();
        test.update(Signal::ScrollDown, start);
        assert!(!test.running());
        test.update(Signal::Toggle, start);
        for signal in [
            Signal::Key { repeat: false },
            Signal::Key { repeat: true },
            Signal::ScrollDown,
            Signal::ScrollUp,
        ] {
            test.update(signal, start + Duration::from_secs(1));
        }
        test.update(Signal::ScrollDown, start + DURATION);
        test.update(Signal::ScrollUp, start + DURATION);
        assert!(matches!(
            test,
            Test::Finished(Counts {
                keys: 1,
                repeats: 1,
                up: 1,
                down: 1
            })
        ));
        test.update(Signal::Toggle, start + DURATION);
        test.update(Signal::Tick, start + DURATION * 2);
        assert!(matches!(test, Test::Finished(c) if c == Counts::default()));
    }

    #[test]
    fn cancelling_and_losing_focus_discard_the_sample() {
        let mut test = Test::default();
        let now = Instant::now();
        test.update(Signal::Toggle, now);
        test.update(Signal::ScrollDown, now);
        test.update(Signal::Toggle, now);
        assert!(matches!(test, Test::Idle));
        test.update(Signal::Toggle, now);
        test.update(
            classify(Event::Window(window::Event::Unfocused)).unwrap(),
            now,
        );
        test.update(Signal::ScrollUp, now);
        assert!(matches!(test, Test::Interrupted));
    }
}
