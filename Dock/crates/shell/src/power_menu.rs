//! Session commands only originate from a live launcher and its own menu.
use crate::acts::At;
use crate::app::App;
use crate::overlay::{Panel, Slot};
use crate::state::{Act, Menu, Session, What};
use smooth_platform::util;
use std::time::{Duration, Instant};

#[derive(Debug, PartialEq, Copy, Clone)]
enum Step {
    Open,
    Ask(Session),
    Execute(Session),
}

// Bind the second click to this instance of the prompt. A repeated key or
// double click on a row must not also accept the newly displayed prompt.
fn step(menu: Option<&What>, slot: Slot, act: &Act, hibernate: bool, now: Instant) -> Option<Step> {
    match (menu, slot, act) {
        (None, Slot::Pop, Act::Open(What::Menu(Menu::Power))) => Some(Step::Open),
        (Some(What::Menu(Menu::Power)), Slot::Menu, Act::Session(action)) => match action {
            Session::Restart | Session::ShutDown => Some(Step::Ask(*action)),
            Session::Hibernate if !hibernate => None,
            _ => Some(Step::Execute(*action)),
        },
        (Some(What::Menu(Menu::ConfirmPower(choice, opened))), Slot::Menu, Act::ConfirmSession(action @ (Session::Restart | Session::ShutDown), stamp))
            if action == choice && stamp == opened && now.saturating_duration_since(*opened) >= Duration::from_millis(400) =>
        {
            Some(Step::Execute(*action))
        }
        _ => None,
    }
}

impl App {
    pub(crate) fn power_action(&mut self, act: Act, at: At) {
        if !matches!(&self.shown.panel, Some(Panel { what: What::Start, monitor, .. }) if *monitor == at.monitor)
            || self.st.start_folder.is_some()
            || self.shown.menu.as_ref().is_some_and(|p| p.monitor != at.monitor)
        {
            return;
        }
        let now = Instant::now();
        let Some(next) = step(self.shown.menu.as_ref().map(|p| &p.what), at.slot, &act, self.st.can_hibernate, now) else { return };
        let button = self.shown.menu.as_ref().map_or(at.from, |p| p.from);
        let fixture = self.quick_fixture();
        let show = match next {
            Step::Open => Menu::Power,
            Step::Ask(action) => Menu::ConfirmPower(action, now),
            Step::Execute(action) => {
                if fixture {
                    let _ = std::fs::write(util::data_dir().join("power-fixture.txt"), format!("{next:?}"));
                }
                if fixture || cfg!(test) || self.run.hands_off {
                    return self.close(true);
                }
                let sent = match action {
                    Session::Lock => util::session::lock(),
                    Session::Sleep => util::session::sleep(),
                    Session::Hibernate => util::session::can_hibernate() && util::session::hibernate(),
                    Session::Restart => util::session::restart(),
                    Session::ShutDown => util::session::shut_down(),
                };
                if sent {
                    // Let Windows handle unsaved documents. Quit only on WM_ENDSESSION.
                    return self.close(true);
                }
                Menu::PowerError
            }
        };
        self.open_menu(What::Menu(show), at.monitor, button.x, button.y);
        if let Some(panel) = &mut self.shown.menu {
            panel.from = button;
            if fixture {
                let state = if next == Step::Open { format!("open {}", u8::from(self.st.can_hibernate)) } else { format!("{next:?}") };
                let _ = std::fs::write(util::data_dir().join("power-fixture.txt"), state);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Session::*;

    #[test]
    fn luma_power_only_launcher_opens_and_plain_actions_require_power_menu() {
        let now = Instant::now();
        let open = Act::Open(What::Menu(Menu::Power));
        assert_eq!(step(None, Slot::Pop, &open, false, now), Some(Step::Open));
        assert_eq!(step(None, Slot::Menu, &open, false, now), None);
        let menu = What::Menu(Menu::Power);
        for which in [Sleep, Lock, Hibernate] {
            let a = Act::Session(which);
            assert_eq!(step(Some(&menu), Slot::Menu, &a, true, now), Some(Step::Execute(which)));
            assert_eq!(step(None, Slot::Menu, &a, true, now), None);
            assert_eq!(step(Some(&menu), Slot::Pop, &a, true, now), None);
        }
        assert_eq!(step(Some(&menu), Slot::Menu, &Act::Session(Hibernate), false, now), None);
    }

    #[test]
    fn luma_power_confirm_matches_action_prompt_and_time() {
        let opened = Instant::now();
        let ready = opened + Duration::from_millis(400);
        for (which, other) in [(Restart, ShutDown), (ShutDown, Restart)] {
            let menu = What::Menu(Menu::Power);
            let request = Act::Session(which);
            let confirm = Act::ConfirmSession(which, opened);
            let asked = What::Menu(Menu::ConfirmPower(which, opened));
            assert_eq!(step(Some(&menu), Slot::Menu, &request, true, opened), Some(Step::Ask(which)));
            assert_eq!(step(Some(&menu), Slot::Menu, &confirm, true, ready), None);
            assert_eq!(step(None, Slot::Menu, &confirm, true, ready), None);
            assert_eq!(step(Some(&asked), Slot::Menu, &request, true, ready), None);
            assert_eq!(step(Some(&asked), Slot::Menu, &Act::None, true, ready), None);
            assert_eq!(step(Some(&asked), Slot::Menu, &Act::ConfirmSession(other, opened), true, ready), None);
            assert_eq!(step(Some(&asked), Slot::Menu, &Act::ConfirmSession(which, ready), true, ready), None);
            assert_eq!(step(Some(&asked), Slot::Menu, &confirm, true, ready - Duration::from_millis(1)), None);
            assert_eq!(step(Some(&asked), Slot::Menu, &confirm, true, ready), Some(Step::Execute(which)));
        }
    }
}
