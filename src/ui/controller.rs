//! UI commands, foreground request coalescing and replies from the service.
use super::{Cmd, Manager, OpenMode, Page, tray};
use codex_switch::{
    model::{PAGE, Query},
    perf::{self, Trace},
    profiles::Stage,
    service::{Job, Reply},
};
use gpui::*;
use std::time::Duration;
use switch_core::Fault;

impl Manager {
    pub(super) fn show(&mut self, show: bool, w: &Window, cx: &mut Context<Self>) {
        if !show && self.tray.as_mut().is_none_or(tray::Tray::unavailable) {
            self.tray = None;
            self.tray_watch = None;
            cx.notify();
            return;
        }
        self.hidden = !show;
        self.watch_tray(w, cx);
        if show {
            self.refresh_usage(None, cx);
        }
        tray::visible(show, w, cx);
        cx.notify();
    }

    // A hidden window must remain reachable even if the system removes its
    // tray icon. On Windows the same check also follows taskbar theme changes.
    pub(super) fn watch_tray(&mut self, w: &Window, cx: &Context<Self>) {
        if self.tray.is_none() || (!self.hidden && !cfg!(windows)) {
            self.tray_watch = None;
        } else if self.tray_watch.is_none() {
            self.tray_watch = Some(cx.spawn_in(w, async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(5)).await;
                    if this
                        .update_in(cx, |view, w, cx| {
                            if view.tray.as_mut().is_some_and(tray::Tray::unavailable) {
                                view.tray = None;
                                view.show(true, w, cx);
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
            Event::Accounts => {
                // Keep the result of a background switch visible on manual open.
                self.page = Page::Accounts;
                return self.show(true, w, cx);
            }
            Event::AddFromWindow => {
                self.show(true, w, cx);
                Cmd::Login
            }
            Event::Exit => Cmd::Exit,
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
        if self.busy {
            if matches!(job, Job::List) {
                self.dirty = true;
            } else {
                self.notice = Some((Fault::InProgress.message(), true));
            }
        } else if self.client.submit(job, &self.query).is_ok() {
            self.usage.cancel();
            self.busy = true;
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
        if !matches!(
            reply,
            Reply::LoginDone(_) | Reply::ProfileStarted | Reply::ProfileDone(_)
        ) {
            self.busy = false;
        }
        match reply {
            Reply::ProfileStarted => self.data.switching = Some(Stage::Opening),
            Reply::ProfileDone(result) => {
                trace.mark(if result.is_ok() {
                    "profile.confirmed"
                } else {
                    "profile.failed"
                });
                self.data.switching = None;
                match result {
                    Ok(message) => self.notice = (!message.is_empty()).then_some((message, false)),
                    Err(Fault::SwitchCancelled) => {
                        self.notice = Some(("已停止等待。已发出的退出或启动请求无法撤回。", false));
                    }
                    Err(e) => self.report_error(e, w, cx),
                }
                self.send(Job::List, cx);
            }
            Reply::LoginDone(result) => {
                self.data.logging_in = false;
                self.page = Page::Accounts;
                self.notice = Some(match result {
                    Ok(()) => {
                        self.query = Query::default();
                        self.search.update(cx, |v, cx| v.set_value("", w, cx));
                        ("Codex 登录成功，账号已保存。", false)
                    }
                    Err(e) => (e.message(), true),
                });
                self.show(true, w, cx);
                self.send(Job::List, cx);
            }
            Reply::Error(e) => {
                trace.mark("worker.failed");
                self.data.switching = None;
                self.data.logging_in = false;
                self.report_error(e, w, cx);
            }
            Reply::Ready(mut data, result, hide) => {
                // The login file moves before the target launch is confirmed.
                if data.switching.is_some() {
                    data.current_slot = self.data.current_slot;
                }
                if result.is_err() {
                    trace.mark("worker.failed");
                }
                if self.tray.is_none() || tray::changed(&self.data, &data) {
                    self.tray =
                        perf::timed("ui.tray", || tray::update(self.tray.take(), &data)).ok();
                    self.watch_tray(w, cx);
                    w.set_window_title("Codex Switch");
                    if self.tray.is_none() {
                        self.show(true, w, cx);
                    }
                }
                // A search or page change superseded this list while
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
                        self.notice = Some((Fault::SwitchCancelled.message(), false))
                    }
                    Err(e) => self.report_error(e, w, cx),
                    Ok(msg) => {
                        if !msg.is_empty() {
                            self.notice = Some((msg, false));
                        }
                        if hide && self.tray.is_some() {
                            self.show(false, w, cx);
                        }
                    }
                }
                if !self.dirty && self.data.rows.is_empty() && self.query.page > 0 {
                    self.query.page = self.data.count.saturating_sub(1) / PAGE;
                    self.dirty = true;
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
        if matches!(cmd, Cmd::Exit) {
            if !self.busy {
                super::window::quit(self.client.clone(), cx);
            }
            return;
        }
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
        if self.busy
            && !matches!(
                cmd,
                Cmd::Go(_) | Cmd::Dismiss | Cmd::Page(_) | Cmd::CancelOpen
            )
        {
            self.notice = Some((Fault::InProgress.message(), true));
            cx.notify();
            return;
        }
        self.notice = None;
        if self.data.switching.is_some()
            && !matches!(
                cmd,
                Cmd::CancelOpen | Cmd::Dismiss | Cmd::Go(Page::Accounts) | Cmd::Page(_)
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
            Cmd::Login => {
                self.page = Page::Accounts;
                self.send(Job::Login, cx);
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
                self.send(
                    Job::OpenCancellable(slot, mode == OpenMode::Login, cancelled),
                    cx,
                );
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
            Cmd::Select(id, page) => {
                if let Some(a) = self.data.rows.iter().find(|r| r.id == id) {
                    self.remark
                        .update(cx, |v, cx| v.set_value(a.remark.clone(), w, cx));
                    self.selected = Some(a.clone());
                    self.page = page;
                }
            }
            Cmd::Change => {
                if let Some(a) = self.selected.take() {
                    self.page = Page::Accounts;
                    self.send(
                        Job::Remark(a.id, self.remark.read(cx).text().to_string()),
                        cx,
                    );
                }
            }
            Cmd::Remove => {
                if let Some(a) = self.selected.take() {
                    self.page = Page::Accounts;
                    self.send(Job::Remove(a.id), cx);
                }
            }
            Cmd::Page(n) => {
                self.query.page = n;
                self.send(Job::List, cx);
            }
            Cmd::Exit | Cmd::Dismiss => {}
        }
        cx.notify();
    }
}
