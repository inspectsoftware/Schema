use std::cell::RefCell;

use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VIRTUAL_KEY, VK_ESCAPE, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_RCONTROL, VK_RMENU,
    VK_RSHIFT, VK_RWIN, VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::{CallNextHookEx, HC_ACTION, KBDLLHOOKSTRUCT, WM_KEYDOWN, WM_SYSKEYDOWN};

use crate::hotkey::{self, Hotkey};
use crate::input_thread::{Hook, InputThread};

#[derive(Debug, PartialEq)]
pub enum Progress {
    Held(String),
    Refused,
    Done(Option<Hotkey>),
}

#[derive(Debug, PartialEq)]
enum Step {
    Pass,
    Swallow,
    Report(Progress),
}

#[derive(Default)]
struct Session {
    down_before: Vec<u16>,
    swallowed: Vec<u16>,
    picked: Option<Option<Hotkey>>,
}

type Report = Box<dyn Fn(Progress)>;

thread_local! {
    static RECORDING: RefCell<Option<(Session, Report)>> = const { RefCell::new(None) };
}

pub fn start(report: impl Fn(Progress) + Send + 'static) -> Result<InputThread, String> {
    let grab = move || {
        let down_before = (1..=254).filter(|&key| unsafe { GetAsyncKeyState(key) } < 0).map(|key| key as u16).collect();
        let session = Session { down_before, ..Session::default() };
        RECORDING.set(Some((session, Box::new(report))));
        Hook::install(on_key)
    };
    InputThread::run(grab, || {}).map_err(|error| error.message())
}

unsafe extern "system" fn on_key(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        if code == HC_ACTION as i32 {
            let key = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
            let down = matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            if swallow(key.vkCode as u16, down) {
                return LRESULT(1);
            }
        }
        CallNextHookEx(None, code, wparam, lparam)
    }
}

fn swallow(key: u16, down: bool) -> bool {
    RECORDING.with_borrow_mut(|recording| {
        let Some((session, report)) = recording else { return false };
        match session.on_key(key, down) {
            Step::Pass => return false,
            Step::Swallow => {}
            Step::Report(progress) => report(progress),
        }
        true
    })
}

impl Session {
    fn on_key(&mut self, key: u16, down: bool) -> Step {
        if down { self.on_down(key) } else { self.on_up(key) }
    }

    fn on_down(&mut self, key: u16) -> Step {
        if self.down_before.contains(&key) {
            return Step::Pass;
        }
        let held = self.held();
        let repeat = self.swallowed.contains(&key);
        if !repeat {
            self.swallowed.push(key);
        }
        if repeat || self.picked.is_some() {
            return Step::Swallow;
        }
        let unmodified = held == NOTHING;
        if hotkey::is_modifier(key) || (key == VK_TAB.0 && unmodified) {
            return self.report_held();
        }
        if key == VK_ESCAPE.0 && unmodified {
            self.picked = Some(None);
            return Step::Swallow;
        }
        let candidate = Hotkey { key, ..held };
        if !candidate.is_allowed() {
            return Step::Report(Progress::Refused);
        }
        self.picked = Some(Some(candidate));
        Step::Report(Progress::Held(candidate.label()))
    }

    fn on_up(&mut self, key: u16) -> Step {
        self.down_before.retain(|&other| other != key);
        let Some(at) = self.swallowed.iter().position(|&other| other == key) else { return Step::Pass };
        self.swallowed.swap_remove(at);
        match self.picked {
            Some(picked) if self.swallowed.is_empty() => Step::Report(Progress::Done(picked)),
            Some(_) => Step::Swallow,
            None if hotkey::is_modifier(key) || key == VK_TAB.0 => self.report_held(),
            None => Step::Swallow,
        }
    }

    fn held(&self) -> Hotkey {
        let any = |keys: &[VIRTUAL_KEY]| keys.iter().any(|key| self.swallowed.contains(&key.0));
        let held = Hotkey {
            ctrl: any(&[VK_LCONTROL, VK_RCONTROL]),
            alt: any(&[VK_LMENU, VK_RMENU]),
            shift: any(&[VK_LSHIFT, VK_RSHIFT]),
            win: any(&[VK_LWIN, VK_RWIN]),
            ..NOTHING
        };
        Hotkey { tab: held == NOTHING && any(&[VK_TAB]), ..held }
    }

    fn report_held(&self) -> Step {
        Step::Report(Progress::Held(self.held().label()))
    }
}

const NOTHING: Hotkey = Hotkey { ctrl: false, alt: false, shift: false, win: false, tab: false, key: 0 };

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_D, VK_RETURN, VK_S};

    fn feed(session: &mut Session, keys: &[(VIRTUAL_KEY, bool)]) -> Step {
        keys.iter().map(|&(key, down)| session.on_key(key.0, down)).last().unwrap()
    }

    fn held(label: &str) -> Step {
        Step::Report(Progress::Held(label.into()))
    }

    fn done(hotkey: Hotkey) -> Step {
        Step::Report(Progress::Done(Some(hotkey)))
    }

    #[test]
    fn applies_only_when_every_key_is_up_in_any_order() {
        for release in [[VK_S, VK_LMENU], [VK_LMENU, VK_S]] {
            let mut session = Session::default();
            assert_eq!(feed(&mut session, &[(VK_LMENU, true)]), held("Alt"));
            assert_eq!(feed(&mut session, &[(VK_S, true)]), held("Alt+S"));
            assert_eq!(feed(&mut session, &[(VK_S, true), (release[0], false)]), Step::Swallow);
            assert_eq!(feed(&mut session, &[(release[1], false)]), done(Hotkey::default()));
        }
    }

    #[test]
    fn refuses_typing_keys_and_keeps_recording() {
        let mut session = Session::default();
        assert_eq!(feed(&mut session, &[(VK_S, true)]), Step::Report(Progress::Refused));
        assert_eq!(feed(&mut session, &[(VK_S, false), (VK_LSHIFT, true), (VK_S, true)]), Step::Report(Progress::Refused));
        assert_eq!(feed(&mut session, &[(VK_S, false), (VK_LSHIFT, false)]), held(""));
        feed(&mut session, &[(VK_RMENU, true), (VK_S, true), (VK_S, false)]);
        assert_eq!(feed(&mut session, &[(VK_RMENU, false)]), done(Hotkey::default()));
    }

    #[test]
    fn escape_cancels_once_released() {
        let mut session = Session::default();
        assert_eq!(feed(&mut session, &[(VK_ESCAPE, true)]), Step::Swallow);
        assert_eq!(feed(&mut session, &[(VK_ESCAPE, false)]), Step::Report(Progress::Done(None)));
    }

    #[test]
    fn tab_is_held_alone_or_the_key_after_a_modifier() {
        let mut session = Session::default();
        assert_eq!(feed(&mut session, &[(VK_TAB, true)]), held("Tab"));
        assert_eq!(feed(&mut session, &[(VK_TAB, false)]), held(""));
        assert_eq!(feed(&mut session, &[(VK_TAB, true), (VK_D, true)]), held("Tab+D"));
        assert_eq!(feed(&mut session, &[(VK_TAB, false), (VK_D, false)]), done(Hotkey { tab: true, key: VK_D.0, ..NOTHING }));

        let mut session = Session::default();
        assert_eq!(feed(&mut session, &[(VK_RCONTROL, true), (VK_TAB, true)]), held("Ctrl+Tab"));
    }

    #[test]
    fn keys_already_down_pass_through_until_released() {
        let mut session = Session { down_before: vec![VK_RETURN.0], ..Session::default() };
        assert_eq!(feed(&mut session, &[(VK_RETURN, true)]), Step::Pass);
        assert_eq!(feed(&mut session, &[(VK_RETURN, false)]), Step::Pass);
        assert_eq!(feed(&mut session, &[(VK_RETURN, true)]), Step::Report(Progress::Refused));
    }
}
