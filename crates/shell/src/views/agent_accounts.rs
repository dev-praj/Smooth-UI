//! Read-only account and quota views for AI agent providers.
use crate::state::{Act, AgentProvider, State};
use crate::ui::{g, Ui};
use smooth_core::i18n::tr;
use smooth_core::{rect, Rect};

#[derive(Clone, Copy)]
pub struct Provider {
    pub id: AgentProvider,
    pub name: &'static str,
    pub mark: &'static str,
}

pub const PROVIDERS: [Provider; 3] = [
    Provider { id: AgentProvider::Codex, name: "Codex", mark: "C" },
    Provider { id: AgentProvider::Copilot, name: "GitHub Copilot", mark: "GH" },
    Provider { id: AgentProvider::Antigravity, name: "Antigravity", mark: "A" },
];

pub fn provider(id: AgentProvider) -> Provider {
    *PROVIDERS.iter().find(|p| p.id == id).unwrap_or(&PROVIDERS[0])
}

pub fn count_label(count: usize) -> String {
    if count == 1 {
        tr("1 account").into()
    } else {
        tr("{} accounts").replace("{}", &count.to_string())
    }
}

pub fn home_height(st: &State) -> f32 {
    26.0 + st.agent_provider.map_or(PROVIDERS.len() as f32 * 51.0, |id| 35.0 + provider_accounts(st, id).len().max(1) as f32 * 70.0 + 50.0)
}

pub fn count(st: &State, id: AgentProvider) -> usize {
    st.agent_accounts.iter().filter(|account| account.provider == id).count()
}

fn provider_accounts(st: &State, id: AgentProvider) -> Vec<smooth_core::agent_accounts::Account> {
    let mut rows: Vec<_> = st
        .agent_accounts
        .iter()
        .filter(|a| a.provider == id)
        .cloned()
        .map(|a| {
            let usage = st.agent_usage.get(&a.id).cloned().unwrap_or_else(|| smooth_core::agent_accounts::Usage::unavailable(tr("Unavailable"), None));
            (a, usage)
        })
        .collect();
    smooth_core::agent_accounts::sort(&mut rows);
    rows.into_iter().map(|(a, _)| a).collect()
}

pub fn home(ui: &mut Ui<'_, '_>, mut area: Rect) {
    let st = ui.st;
    ui.text(tr("Accounts"), area.cut_top(21.0), 11.5, 600, ui.c.faint);
    area.cut_top(5.0);
    match st.agent_provider {
        Some(id) => {
            let p = provider(id);
            let mut head = area.cut_top(30.0);
            ui.icon_button(head.cut_right(28.0), g::REFRESH, tr("Refresh"), Act::AgentRefresh);
            ui.icon_button(head.cut_left(30.0), g::BACK, tr("Back"), Act::AgentProvider(None));
            ui.text(tr(p.name), head.inset(38.0, 0.0), 14.0, 600, ui.c.text);
            area.cut_top(5.0);
            let accounts = provider_accounts(st, id);
            for account in &accounts {
                real_account(ui, area.cut_top(66.0), account, st.agent_usage.get(&account.id));
                area.cut_top(4.0);
            }
            if accounts.is_empty() {
                ui.text(tr("No accounts connected"), area.cut_top(24.0), 12.0, 400, ui.c.dim);
            }
            if st.agent_accounts_loading {
                ui.text(tr("Signing in…"), area.cut_top(20.0), 12.0, 400, ui.c.dim);
            }
            if let Some(error) = &st.agent_accounts_error {
                ui.para(error, area.cut_top(40.0), 11.5, ui.c.dim);
            }
        }
        None => {
            for p in PROVIDERS {
                let r = area.cut_top(46.0);
                let count = count_label(provider_accounts(st, p.id).len());
                let hit = ui.spot(r, &format!("{} · {count}", tr(p.name)), 12.0, Act::AgentProvider(Some(p.id)));
                hit.detail = tr("Accounts").into();
                ui.p.fill(r, 12.0, ui.c.card);
                let badge = rect(r.x + 8.0, r.cy() - 15.0, 30.0, 30.0);
                ui.p.fill(badge, 10.0, ui.c.track);
                ui.center(p.mark, badge, if p.mark.len() > 1 { 10.0 } else { 14.0 }, 600, ui.c.accent);
                ui.text(tr(p.name), rect(r.x + 48.0, r.y + 6.0, r.w - 90.0, 18.0), 13.0, 600, ui.c.text);
                ui.text(&count, rect(r.x + 48.0, r.y + 25.0, r.w - 90.0, 15.0), 11.5, 400, ui.c.dim);
                ui.p.icon(g::RIGHT, rect(r.right() - 25.0, r.cy() - 8.0, 16.0, 16.0), 12.0, ui.c.dim);
                area.cut_top(5.0);
            }
        }
    }
}

pub(super) fn real_account(ui: &mut Ui<'_, '_>, r: Rect, a: &smooth_core::agent_accounts::Account, usage: Option<&smooth_core::agent_accounts::Usage>) {
    ui.p.fill(r, 12.0, ui.c.card);
    let face = rect(r.x + 8.0, r.y + 10.0, 32.0, 32.0);
    ui.p.circle(face.cx(), face.cy(), 16.0, ui.c.track);
    let initial = a.email.as_deref().filter(|s| !s.is_empty()).or_else(|| (!a.display_name.is_empty()).then_some(a.display_name.as_str())).unwrap_or("?");
    ui.center(&initial[..initial.chars().next().unwrap().len_utf8()], face, 13.0, 600, ui.c.text);
    ui.text(a.email.as_deref().filter(|s| !s.is_empty()).unwrap_or(&a.display_name), rect(r.x + 48.0, r.y + 6.0, r.w - 58.0, 18.0), 12.0, 600, ui.c.text);
    let text = match usage.map(|u| &u.status) {
        Some(smooth_core::agent_accounts::Status::Available) => {
            let Some(percent) = usage.and_then(|u| u.remaining_percent) else {
                ui.text(tr("Unavailable"), rect(r.x + 48.0, r.y + 27.0, r.w - 58.0, 15.0), 10.5, 400, ui.c.dim);
                return;
            };
            let now = smooth_platform::util::now();
            let reset = usage.and_then(|u| u.reset_at).map(|at| at - now).filter(|remaining| *remaining > 0).map(smooth_core::i18n::span).unwrap_or_else(|| tr("Unavailable").to_string());
            let checked = usage.and_then(|u| u.last_checked).map_or_else(
                || tr("just now").to_string(),
                |at| {
                    let age = (now - at).max(0);
                    if age < 60 {
                        tr("just now").to_string()
                    } else {
                        smooth_core::i18n::span(age)
                    }
                },
            );
            tr("{}% remaining · reset in {} · checked {}").replacen("{}", &format!("{percent:.0}"), 1).replacen("{}", &reset, 1).replacen("{}", &checked, 1)
        }
        Some(smooth_core::agent_accounts::Status::Unavailable(reason) | smooth_core::agent_accounts::Status::Error(reason)) => format!("{}: {reason}", tr("Unavailable")),
        None => tr("Unavailable").into(),
    };
    ui.text(&text, rect(r.x + 48.0, r.y + 25.0, r.w - 58.0, 16.0), 10.5, 400, ui.c.dim);
    if let Some(percent) = usage.and_then(|u| u.remaining_percent) {
        let bar = rect(r.right() - 84.0, r.y + 44.0, 74.0, 5.0);
        ui.p.fill(bar, 2.5, ui.c.track);
        ui.p.fill(rect(bar.x, bar.y, bar.w * percent / 100.0, bar.h), 2.5, ui.c.accent);
    }
}

pub fn settings(ui: &mut Ui<'_, '_>, mut area: Rect) {
    ui.text(tr("Accounts"), area.cut_top(21.0), 12.0, 600, ui.c.dim);
    area.cut_top(6.0);
    match ui.st.agent_provider {
        Some(id) => {
            let p = provider(id);
            let mut head = area.cut_top(36.0);
            ui.icon_button(head.cut_left(34.0).center(32.0, 32.0), g::BACK, tr("Back"), Act::AgentProvider(None));
            ui.text(tr(p.name), head.inset(8.0, 0.0), 17.0, 600, ui.c.text);
            area.cut_top(5.0);
            let accounts = provider_accounts(ui.st, id);
            settings_real_accounts(ui, area, &accounts);
            if accounts.is_empty() {
                ui.text(tr("No accounts connected"), area.cut_top(22.0), 12.0, 400, ui.c.dim);
            }
            area.cut_top(accounts.len() as f32 * 74.0 + 8.0);
            let antigravity_connected = id == AgentProvider::Antigravity && !accounts.is_empty();
            let (label, action) = if ui.st.agent_accounts_loading {
                (tr("Signing in…"), Act::None)
            } else if antigravity_connected {
                (tr("Account connected"), Act::None)
            } else {
                (tr("Add account"), Act::AgentAdd(id))
            };
            ui.button(area.cut_top(36.0), Some(g::ADD), label, crate::ui::Kind::Normal, action);
            if let Some(error) = &ui.st.agent_accounts_error {
                area.cut_top(8.0);
                ui.para(error, area.cut_top(56.0), 12.0, ui.c.dim);
            }
            if antigravity_connected {
                area.cut_top(8.0);
                ui.para(tr("The official Antigravity CLI supports one signed-in account on this machine."), area.cut_top(38.0), 11.5, ui.c.dim);
            }
        }
        None => {
            for p in PROVIDERS {
                let r = area.cut_top(68.0).inset(0.0, 3.0);
                let sub = count_label(provider_accounts(ui.st, p.id).len());
                let hit = ui.spot(r, &format!("{} · {sub}", tr(p.name)), 14.0, Act::AgentProvider(Some(p.id)));
                hit.detail = tr("Accounts").into();
                ui.p.fill(r, 14.0, ui.c.card);
                let badge = rect(r.x + 14.0, r.cy() - 17.0, 34.0, 34.0);
                ui.p.fill(badge, 11.0, ui.c.track);
                ui.center(p.mark, badge, if p.mark.len() > 1 { 11.0 } else { 15.0 }, 600, ui.c.accent);
                ui.text(tr(p.name), rect(r.x + 62.0, r.y + 12.0, r.w - 100.0, 20.0), 14.0, 600, ui.c.text);
                ui.text(&sub, rect(r.x + 62.0, r.y + 35.0, r.w - 100.0, 18.0), 12.0, 400, ui.c.dim);
                ui.p.icon(g::RIGHT, rect(r.right() - 30.0, r.cy() - 8.0, 16.0, 16.0), 12.0, ui.c.dim);
                area.cut_top(4.0);
            }
        }
    }
}

fn settings_real_accounts(ui: &mut Ui<'_, '_>, mut area: Rect, accounts: &[smooth_core::agent_accounts::Account]) {
    for account in accounts {
        let mut r = area.cut_top(70.0).inset(0.0, 3.0);
        ui.p.fill(r, 14.0, ui.c.card);
        let face = rect(r.x + 14.0, r.cy() - 17.0, 34.0, 34.0);
        ui.p.circle(face.cx(), face.cy(), 17.0, ui.c.track);
        let initial = account.email.as_deref().filter(|s| !s.is_empty()).unwrap_or(&account.display_name);
        ui.center(&initial[..initial.chars().next().map_or(0, char::len_utf8)], face, 14.0, 600, ui.c.text);
        r.cut_left(58.0);
        let remove_w = 92.0;
        ui.button(rect(r.right() - remove_w, r.cy() - 16.0, remove_w, 32.0), None, tr("Remove"), crate::ui::Kind::Normal, Act::AgentRemove(account.id.clone()));
        r.cut_right(remove_w + 10.0);
        ui.text(account.email.as_deref().filter(|s| !s.is_empty()).unwrap_or(&account.display_name), rect(r.x, r.y + 10.0, r.w, 19.0), 13.5, 600, ui.c.text);
        let status = ui.st.agent_usage.get(&account.id).map_or_else(
            || tr("Unavailable").to_string(),
            |u| match &u.status {
                smooth_core::agent_accounts::Status::Available => {
                    u.remaining_percent.map_or_else(|| tr("Unavailable").to_string(), |percent| tr("{}% remaining").replace("{}", &format!("{percent:.0}")))
                }
                smooth_core::agent_accounts::Status::Unavailable(reason) | smooth_core::agent_accounts::Status::Error(reason) => format!("{}: {reason}", tr("Unavailable")),
            },
        );
        ui.text(&status, rect(r.x, r.y + 32.0, r.w, 17.0), 11.5, 400, ui.c.dim);
    }
}
