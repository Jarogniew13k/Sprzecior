//! Sprzęcior: informacje o sprzęcie, czujniki, S.M.A.R.T. i menedżer urządzeń.

mod fmt;
mod helper;
mod report;
mod sys;
mod ui;

use adw::prelude::*;
use gtk::{gio, glib};

fn main() -> glib::ExitCode {
    let arg = std::env::args().nth(1);
    match arg.as_deref() {
        // Tryb z uprawnieniami administratora, uruchamiany przez pkexec.
        Some("--helper") => std::process::exit(helper::main()),
        Some("--report") => {
            let root = sys::Root::detect();
            let inv = sys::Inventory::collect(&root);
            print!("{}", report::text(&inv, &Default::default(), &[], false));
            return glib::ExitCode::SUCCESS;
        }
        _ => {}
    }
    gio::resources_register_include!("sprzecior.gresource").expect("wbudowane zasoby");
    let app = adw::Application::builder()
        .application_id(ui::APP_ID)
        .resource_base_path(ui::RES)
        .build();
    let quit = gio::ActionEntry::builder("quit")
        .activate(|app: &adw::Application, _, _| {
            // Zamknięcie okna zapisuje jego rozmiar.
            for w in app.windows() {
                w.close();
            }
        })
        .build();
    app.add_action_entries([quit]);
    app.connect_activate(ui::window::start);
    app.run()
}
