use crate::remote::Remote;
use muda::{Menu, PredefinedMenuItem, Submenu};
use serde_json::{Value, json};
use std::{sync::mpsc, thread};
use tao::{
    dpi::{LogicalPosition, LogicalSize},
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    platform::macos::{ActivationPolicy, EventLoopExtMacOS},
    window::WindowBuilder,
};
use wry::WebViewBuilder;

pub fn run() -> anyhow::Result<()> {
    let mut events = EventLoopBuilder::<Value>::with_user_event().build();
    events.set_activation_policy(ActivationPolicy::Accessory);
    events.set_activate_ignoring_other_apps(false);
    let menu = Menu::new();
    let app = Submenu::new("Redrive", true);
    app.append(&PredefinedMenuItem::quit(None))?;
    let edit = Submenu::new("Edit", true);
    edit.append_items(&[
        &PredefinedMenuItem::undo(None),
        &PredefinedMenuItem::redo(None),
        &PredefinedMenuItem::separator(),
        &PredefinedMenuItem::cut(None),
        &PredefinedMenuItem::copy(None),
        &PredefinedMenuItem::paste(None),
        &PredefinedMenuItem::select_all(None),
    ])?;
    menu.append_items(&[&app, &edit])?;
    menu.init_for_nsapp();
    let mut builder = WindowBuilder::new()
        .with_title("Redrive")
        .with_inner_size(LogicalSize::new(380., 560.))
        .with_min_inner_size(LogicalSize::new(340., 260.))
        .with_always_on_top(true)
        .with_visible_on_all_workspaces(true)
        .with_focused(false);
    if let Some(screen) = events.primary_monitor() {
        let scale = screen.scale_factor();
        let origin = screen.position().to_logical::<f64>(scale);
        let size = screen.size().to_logical::<f64>(scale);
        builder = builder.with_position(LogicalPosition::new(
            origin.x + size.width - 400.,
            origin.y + 54.,
        ));
    }
    let window = builder.build(&events)?;
    let proxy = events.create_proxy();
    let (tx, rx) = mpsc::channel::<Value>();
    // Keep database and socket I/O off the window thread. Serialize sends.
    thread::spawn(move || {
        let mut remote = None;
        for request in rx {
            let kind = request["type"].clone();
            let result = (|| {
                if remote.is_none() {
                    remote = Some(Remote::connect()?);
                }
                remote.as_mut().unwrap().request(request)
            })();
            let response = result.unwrap_or_else(|e| {
                remote = None;
                json!({"error":format!("{e:#}"),"requestType":kind})
            });
            if proxy.send_event(response).is_err() {
                break;
            }
        }
    });
    let html = concat!(
        "<!doctype html><meta charset=utf-8><meta name=viewport content='width=device-width,initial-scale=1'>",
        "<meta http-equiv=Content-Security-Policy content=\"default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'\">",
        "<style>",
        include_str!("../dist/app.css"),
        "</style><div id=root></div><script>",
        include_str!("../dist/app.js"),
        "</script>"
    );
    let webview = WebViewBuilder::new()
        .with_html(html.replacen(
            "</script>",
            "<\\/script>",
            html.matches("</script>").count() - 1,
        ))
        .with_focused(false)
        .with_accept_first_mouse(true)
        .with_navigation_handler(|url| url == "about:blank")
        .with_ipc_handler(move |message| {
            if let Ok(request) = serde_json::from_str(message.body()) {
                let _ = tx.send(request);
            }
        })
        .build(&window)?;
    events.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => *flow = ControlFlow::Exit,
            Event::UserEvent(response) => {
                if let Err(error) = webview.evaluate_script(&format!("window.redrive({response})"))
                {
                    eprintln!("{error}");
                }
            }
            _ => {}
        }
    });
}
