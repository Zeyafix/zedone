use crate::{
    application::{Action, Application},
    desktop,
};
use std::{path::PathBuf, sync::Arc};
use tao::{
    event::Event,
    event_loop::{ControlFlow, EventLoopBuilder},
    platform::run_return::EventLoopExtRunReturn,
};
use tray_icon::{
    Icon, TrayIconBuilder,
    menu::{Menu, MenuEvent, MenuItem},
};

enum UserEvent {
    Ready(Arc<Application>, tokio::runtime::Handle),
    Action(Action),
    Finished(std::result::Result<(), String>),
}
pub fn run(directory: PathBuf, open_browser: bool) -> desktop::Result<()> {
    let title =
        crate::installation::package()?.map_or_else(|| "ZeDone".to_owned(), |p| p.identity.name);
    let mut event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let worker = std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())
            .and_then(|runtime| {
                runtime
                    .block_on(desktop::launch(&directory, open_browser, |app| {
                        let _ = proxy
                            .send_event(UserEvent::Ready(app, tokio::runtime::Handle::current()));
                    }))
                    .map_err(|e| e.to_string())
            });
        let _ = proxy.send_event(UserEvent::Finished(result));
    });
    let mut tray = None;
    let mut active: Option<(Arc<Application>, tokio::runtime::Handle)> = None;
    let mut result = Ok(());
    let events = event_loop.create_proxy();
    let open_item = MenuItem::with_id("application.open", format!("Открыть {title}"), true, None);
    let stop_item = MenuItem::with_id("application.stop", format!("Завершить {title}"), true, None);
    let previous = MenuEvent::set_event_handler(Some(Arc::new(move |event| {
        let action = match event.id.as_ref() {
            "application.open" => Action::Open,
            "application.stop" => Action::Stop,
            _ => return,
        };
        let _ = events.send_event(UserEvent::Action(action));
    })));
    event_loop.run_return(|event, _, flow| {
        *flow = ControlFlow::Wait;
        if let Event::UserEvent(event) = event {
            match event {
                UserEvent::Ready(app, handle) => {
                    let created = (|| -> desktop::Result<_> {
                        let menu = Menu::new();
                        menu.append_items(&[&open_item, &stop_item])?;
                        let mut rgba = Vec::with_capacity(32 * 32 * 4);
                        for y in 0..32 {
                            for x in 0..32 {
                                let stroke = (7..=24).contains(&x)
                                    && ((7..=10).contains(&y)
                                        || (21..=24).contains(&y)
                                        || (7..=24).contains(&y) && (x + y - 31i32).abs() <= 2);
                                rgba.extend_from_slice(if stroke {
                                    &[134, 210, 185, 255]
                                } else {
                                    &[32, 36, 40, 255]
                                });
                            }
                        }
                        Ok(TrayIconBuilder::new()
                            .with_id("zedone")
                            .with_tooltip(title.as_str())
                            .with_icon(Icon::from_rgba(rgba, 32, 32)?)
                            .with_menu(Box::new(menu))
                            .build()?)
                    })();
                    match created {
                        Ok(icon) => tray = Some(icon),
                        Err(error) => {
                            result = Err(error.to_string());
                            app.begin_shutdown();
                        }
                    }
                    active = Some((app, handle));
                }
                UserEvent::Action(action) => {
                    if let Some((app, handle)) = &active {
                        let app = app.clone();
                        handle.spawn(async move {
                            let Some(session) = app.shell.maintenance_session() else {
                                eprintln!("ZeDone owner session unavailable");
                                return;
                            };
                            if app.execute(action, &session.key).await.is_err() {
                                eprintln!(
                                    "ZeDone application action failed; retry or use CLI status"
                                );
                            }
                        });
                    }
                }
                UserEvent::Finished(outcome) => {
                    if outcome.is_err() {
                        result = outcome;
                    }
                    *flow = ControlFlow::Exit;
                }
            }
        }
    });
    if let Some((application, _)) = &active {
        application.begin_shutdown();
    }
    drop(tray);
    MenuEvent::set_event_handler(previous);
    worker.join().map_err(|_| "application worker failed")?;
    result.map_err(Into::into)
}
