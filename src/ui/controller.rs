//! UI commands, foreground request coalescing and replies from the service.
use super::{Cmd, Manager, OpenMode, Page, tray};
use codex_switch::{
    model::Query,
    perf::{self, Trace},
    profiles::Stage,
    service::{Job, Reply},
};
use gpui::*;
use gpui_component::WindowExt;
use std::time::Duration;
use switch_core::Fault;

impl Manager {
    fn show_message(&mut self, message: &'static str, cx: &mut Context<Self>) {
        self.show_timed_notice(message, false, cx);
    }

    pub(super) fn show_timed_notice(
        &mut self,
        message: &'static str,
        error: bool,
        cx: &mut Context<Self>,
    ) {
        self.notice = (!message.is_empty()).then_some((message, error));
        self.notice_timer = self.notice.map(|notice| {
            cx.spawn(async move |view, cx| {
                cx.background_executor().timer(Duration::from_secs(3)).await;
                let _ = view.update(cx, |view, cx| {
                    if view.notice == Some(notice) {
                        view.notice = None;
                        cx.notify();
                    }
                });
            })
        });
    }

    pub(super) fn show(&mut self, show: bool, w: &Window, cx: &mut Context<Self>) {
        if !show && !tray::maintain(&mut self.tray, &self.data) {
            self.watch_tray(w, cx);
            cx.notify();
            return;
        }
        self.set_visible(show, w, cx);
    }

    fn set_visible(&mut self, show: bool, w: &Window, cx: &mut Context<Self>) {
        self.hidden = !show;
        self.watch_tray(w, cx);
        if show {
            self.refresh_usage(None, cx);
        }
        tray::visible(show, w, cx);
        cx.notify();
    }

    // A hidden window must remain reachable even if the system removes its
    // tray icon. Keep retrying on Windows while Explorer is unavailable.
    pub(super) fn watch_tray(&mut self, w: &Window, cx: &Context<Self>) {
        if !cfg!(windows) && (self.tray.is_none() || !self.hidden) {
            self.tray_watch = None;
        } else if self.tray_watch.is_none() {
            self.tray_watch = Some(cx.spawn_in(w, async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(5)).await;
                    if this
                        .update_in(cx, |view, w, cx| {
                            let was_available = view.tray.is_some();
                            let available = tray::maintain(&mut view.tray, &view.data);
                            if !available && view.hidden {
                                view.show(true, w, cx);
                            } else if was_available != available {
                                cx.notify();
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            }));
        }
    }

    pub(super) fn menu(&mut self, event: tray::Event, w: &mut Window, cx: &mut Context<Self>) {
        use tray::Event;
        let cmd = match event {
            Event::Toggle => return self.show(self.hidden, w, cx),
            // macOS can restore a hidden app from the Dock even without a tray icon.
            #[cfg(target_os = "macos")]
            Event::Hide => return self.set_visible(false, w, cx),
            Event::Exit => {
                if !self.busy {
                    super::window::quit(self.client.clone(), cx);
                }
                return;
            }
            // Native menus and shortcuts can still fire behind a modal dialog.
            _ if w.has_active_dialog(cx) => return self.show(true, w, cx),
            Event::Accounts => {
                // Keep the result of a background switch visible on manual open.
                self.page = Page::Accounts;
                return self.show(true, w, cx);
            }
            Event::AddAccount => {
                self.show(true, w, cx);
                Cmd::Login
            }
            Event::Uninstall => {
                self.show(true, w, cx);
                Cmd::ConfirmUninstall
            }
            Event::Account(id) => {
                let Some(slot) = self
                    .data
                    .menu
                    .iter()
                    .find(|r| r.id == id)
                    .and_then(|r| r.slot)
                else {
                    return;
                };
                Cmd::Open(slot, OpenMode::Tray)
            }
        };
        self.dispatch(cmd, w, cx);
    }

    fn report_error(&mut self, error: Fault, w: &Window, cx: &mut Context<Self>) {
        self.notice = Some((error.message(), true));
        if !matches!(self.active_switch, Some((_, OpenMode::Tray))) {
            self.show(true, w, cx);
        }
    }

    pub(super) fn send(&mut self, job: Job, cx: &mut Context<Self>) {
        let _context = self.trace.enter();
        let is_list = matches!(job, Job::List);
        if self.busy {
            if is_list {
                self.dirty = true;
            } else {
                self.notice = Some((Fault::InProgress.message(), true));
            }
        } else if self.client.submit(job, &self.query).is_ok() {
            self.usage.cancel();
            self.busy = true;
            self.refreshing_list = is_list;
        } else {
            self.notice = Some((Fault::Store.message(), true));
        }
        cx.notify();
    }

    pub(super) fn receive(&mut self, reply: Reply, w: &mut Window, cx: &mut Context<Self>) {
        let trace = self.trace;
        let _context = trace.enter();
        let update = perf::span("ui.receive");
        let list_updated = matches!(&reply, Reply::Ready(..));
        let previous_stage = (self.data.switching, self.data.logging_in);
        if matches!(reply, Reply::Ready(..) | Reply::Error(_)) {
            self.busy = false;
            self.starting_login = false;
            self.refreshing_list = false;
        }
        match reply {
            Reply::Imported => return self.send(Job::List, cx),
            Reply::ThemeSaveFailed => return self.theme_save_failed(cx),
            Reply::ProfileStarted => self.data.switching = Some(Stage::Opening),
            Reply::ProfileDone(result) => {
                trace.mark(if result.is_ok() {
                    "profile.confirmed"
                } else {
                    "profile.failed"
                });
                self.data.switching = None;
                match result {
                    Ok(message) => self.show_message(message, cx),
                    Err(Fault::SwitchCancelled) => {
                        self.show_message("已停止等待。已发出的退出或启动请求无法撤回。", cx);
                    }
                    Err(e) => self.report_error(e, w, cx),
                }
                self.send(Job::List, cx);
            }
            Reply::LoginDone(result) => {
                self.data.logging_in = false;
                self.page = Page::Accounts;
                match result {
                    Ok(()) => {
                        self.query = Query::default();
                        self.account_scroll
                            .scroll_to_item_strict(0, ScrollStrategy::Top);
                        self.search.update(cx, |v, cx| v.set_value("", w, cx));
                        self.show_message("Codex 登录成功，账号已保存。", cx);
                    }
                    Err(e) => self.notice = Some((e.message(), true)),
                }
                self.show(true, w, cx);
                self.send(Job::List, cx);
            }
            Reply::Error(e) => {
                trace.mark("worker.failed");
                self.data.switching = None;
                self.data.logging_in = false;
                self.report_error(e, w, cx);
            }
            Reply::Ready(mut data, result) => {
                if result.is_err() {
                    trace.mark("worker.failed");
                }
                if self.tray.is_none() || tray::changed(&self.data, &data) {
                    self.tray = perf::timed("ui.tray", || tray::update(self.tray.take(), &data));
                    self.watch_tray(w, cx);
                    w.set_window_title("Codex Switch");
                    if self.tray.is_none() {
                        self.show(true, w, cx);
                    }
                }
                // A new search superseded this list while
                // it was in flight. Keep command results and operation state.
                if self.dirty {
                    data.rows = std::mem::take(&mut self.data.rows);
                    data.count = self.data.count;
                }
                self.data = data;
                if let Some(a) = &self.selected
                    && let Some(row) = self.data.rows.iter().find(|r| r.id == a.id)
                {
                    self.selected = Some(row.clone());
                }
                match result {
                    Err(Fault::SwitchCancelled) => {
                        self.show_message(Fault::SwitchCancelled.message(), cx)
                    }
                    Err(e) => self.report_error(e, w, cx),
                    Ok(msg) => {
                        if !msg.is_empty() {
                            self.show_message(msg, cx);
                        }
                    }
                }
                if self.dirty {
                    self.dirty = false;
                    self.send(Job::List, cx);
                }
            }
        }
        if (self.data.switching, self.data.logging_in) != previous_stage {
            self.operation_poll = self.data.needs_poll().then(|| {
                let login = self.data.logging_in;
                let client = self.client.clone();
                cx.spawn(async move |_, cx| {
                    // Check each new stage immediately, then back off if the user
                    // needs to enter Codex before the desktop opens its storage.
                    if login {
                        loop {
                            cx.background_executor().timer(Duration::from_secs(1)).await;
                            client.poll();
                        }
                    }
                    let mut delay = 100;
                    loop {
                        {
                            let _context = trace.enter();
                            client.poll();
                        }
                        trace.mark("timer.start");
                        cx.background_executor()
                            .timer(Duration::from_millis(delay))
                            .await;
                        trace.mark("timer.fired");
                        delay = (delay + 50).min(750);
                    }
                })
            });
        }
        // Keep the indicator on the row through the final list refresh.
        if self.data.switching.is_none() {
            self.switch_guard = None;
        }
        if !self.busy && self.data.switching.is_none() {
            self.active_switch = None;
        }
        if list_updated {
            self.refresh_usage(None, cx);
        }
        if !self.hidden {
            cx.notify();
        }
        drop(update);
        if trace.enabled() && self.active_switch.is_none() {
            trace.mark("switch.done");
            w.on_next_frame(move |_, _| trace.mark("ui.final_frame"));
            self.trace = Trace::default();
        }
    }

    pub(super) fn dispatch(&mut self, cmd: Cmd, w: &mut Window, cx: &mut Context<Self>) {
        if self.data.logging_in
            && !matches!(
                cmd,
                Cmd::CancelLogin | Cmd::Dismiss | Cmd::Go(Page::Accounts)
            )
        {
            self.notice = Some(("请先完成或取消 Codex 登录。", true));
            cx.notify();
            return;
        }
        if self.busy && !matches!(cmd, Cmd::Go(_) | Cmd::Dismiss | Cmd::CancelOpen) {
            self.notice = Some((Fault::InProgress.message(), true));
            cx.notify();
            return;
        }
        self.notice = None;
        self.notice_timer = None;
        if self.data.switching.is_some()
            && !matches!(
                cmd,
                Cmd::CancelOpen | Cmd::Dismiss | Cmd::Go(Page::Accounts)
            )
        {
            self.notice = Some(("正在切换账号。请等待完成或先停止等待。", true));
            cx.notify();
            return;
        }
        if self.preview && matches!(cmd, Cmd::Open(..) | Cmd::Login) {
            self.notice = Some(("预览模式不会创建或打开真实配置。", true));
            cx.notify();
            return;
        }
        match cmd {
            Cmd::Go(page) => self.page = page,
            Cmd::ConfirmUninstall | Cmd::Uninstall if self.preview => {
                self.show_timed_notice("预览模式无法清除本地数据。", true, cx);
            }
            Cmd::ConfirmUninstall | Cmd::Uninstall if self.data.pending => {
                self.show_timed_notice("上次切换尚未确认，请先处理后再清除本地数据。", true, cx);
            }
            Cmd::ConfirmUninstall => self.confirm_uninstall(w, cx),
            Cmd::Uninstall => self.uninstall(w, cx),
            Cmd::Login => {
                self.page = Page::Accounts;
                self.send(Job::Login, cx);
                self.starting_login = self.busy;
            }
            Cmd::CancelLogin => self.send(Job::CancelLogin, cx),
            Cmd::Open(slot, mode) => {
                self.trace = Trace::start();
                let trace = self.trace;
                if trace.enabled() {
                    w.on_next_frame(move |_, _| trace.mark("ui.first_frame"));
                }
                if mode != OpenMode::Tray {
                    self.page = Page::Accounts;
                }
                let (guard, cancelled) = crossbeam_channel::bounded(0);
                self.send(Job::OpenCancellable(slot, cancelled), cx);
                if self.busy {
                    self.switch_guard = Some(guard);
                    self.active_switch = Some((slot, mode));
                    trace.mark("ui.submitted");
                } else {
                    trace.mark("ui.rejected");
                    self.trace = Trace::default();
                }
            }
            Cmd::CancelOpen => {
                // Wake both blocked probes without queueing behind them.
                if let Some(guard) = self.switch_guard.take() {
                    self.trace.mark("ui.cancel");
                    drop(guard);
                    let _context = self.trace.enter();
                    self.client.poll();
                }
            }
            Cmd::SelectDelete(id) => {
                if let Some(a) = self.data.rows.iter().find(|r| r.id == id) {
                    self.selected = Some(a.clone());
                    self.page = Page::Delete;
                }
            }
            Cmd::EditRemark(id) => self.edit_remark(id, w, cx),
            Cmd::Change(id) => {
                self.send(Job::Remark(id, self.remark.read(cx).text().to_string()), cx)
            }
            Cmd::Remove => {
                if let Some(a) = self.selected.take() {
                    self.page = Page::Accounts;
                    self.send(Job::Remove(a.id), cx);
                }
            }
            Cmd::Dismiss => {}
        }
        cx.notify();
    }
}
