//! Interface GTK4 / libadwaita.

mod images;
mod prefs;
mod share_dialog;
mod updates;
mod window;

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

use crate::api::ApiError;
use crate::config::{Config, APP_ID};

pub use window::Win;
pub(crate) use updates::check as check_updates;

/// Exécute `work` hors de l'interface, puis `done(résultat)` ou `fail(message)` dans l'interface.
pub fn run<T, W, D, F>(work: W, done: D, fail: F)
where
    T: Send + 'static,
    W: FnOnce() -> Result<T, ApiError> + Send + 'static,
    D: FnOnce(T) + 'static,
    F: FnOnce(String) + 'static,
{
    glib::spawn_future_local(async move {
        match gio::spawn_blocking(work).await {
            Ok(Ok(v)) => done(v),
            Ok(Err(e)) => fail(e.0),
            // erreur inattendue : on la montre plutôt que de planter
            Err(p) => {
                let m = p
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
                    .unwrap_or_else(|| "erreur inconnue".into());
                fail(format!("Erreur interne : {m}"))
            }
        }
    });
}

const SHORTCUTS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<interface>
  <object class="GtkShortcutsWindow" id="help_overlay">
    <property name="modal">1</property>
    <child><object class="GtkShortcutsSection"><property name="section-name">main</property>
      <child><object class="GtkShortcutsGroup"><property name="title">Articles</property>
        <child><object class="GtkShortcutsShortcut"><property name="title">Article suivant</property><property name="accelerator">j</property></object></child>
        <child><object class="GtkShortcutsShortcut"><property name="title">Article précédent</property><property name="accelerator">k</property></object></child>
        <child><object class="GtkShortcutsShortcut"><property name="title">Favori</property><property name="accelerator">s</property></object></child>
        <child><object class="GtkShortcutsShortcut"><property name="title">Lu / non lu</property><property name="accelerator">m</property></object></child>
        <child><object class="GtkShortcutsShortcut"><property name="title">Ouvrir l'original</property><property name="accelerator">o</property></object></child>
        <child><object class="GtkShortcutsShortcut"><property name="title">Lire plus tard (Karakeep)</property><property name="accelerator">l</property></object></child>
        <child><object class="GtkShortcutsShortcut"><property name="title">Partager</property><property name="accelerator">p</property></object></child>
      </object></child>
      <child><object class="GtkShortcutsGroup"><property name="title">Général</property>
        <child><object class="GtkShortcutsShortcut"><property name="title">Actualiser</property><property name="accelerator">r</property></object></child>
        <child><object class="GtkShortcutsShortcut"><property name="title">Rechercher</property><property name="accelerator">&lt;Control&gt;f</property></object></child>
        <child><object class="GtkShortcutsShortcut"><property name="title">Abonnements</property><property name="accelerator">F9</property></object></child>
        <child><object class="GtkShortcutsShortcut"><property name="title">Préférences</property><property name="accelerator">&lt;Control&gt;comma</property></object></child>
        <child><object class="GtkShortcutsShortcut"><property name="title">Raccourcis clavier</property><property name="accelerator">&lt;Control&gt;question</property></object></child>
        <child><object class="GtkShortcutsShortcut"><property name="title">Quitter</property><property name="accelerator">&lt;Control&gt;q</property></object></child>
      </object></child>
    </object></child>
  </object>
</interface>
"#;

pub fn main() -> glib::ExitCode {
    glib::set_prgname(Some(APP_ID)); // GNOME associe la fenêtre au lanceur et à son icône
    glib::set_application_name("FeedRSS");
    let app = adw::Application::builder().application_id(APP_ID).build();
    let cfg: Rc<RefCell<Config>> = Rc::new(RefCell::new(Config::default()));
    let win: Rc<RefCell<Option<Rc<Win>>>> = Rc::new(RefCell::new(None));

    app.connect_startup({
        let cfg = cfg.clone();
        let win = win.clone();
        move |app| {
            *cfg.borrow_mut() = Config::load();
            let add = |name: &str, accels: &[&str], f: Box<dyn Fn()>| {
                let a = gio::SimpleAction::new(name, None);
                a.connect_activate(move |_, _| f());
                app.add_action(&a);
                if !accels.is_empty() {
                    app.set_accels_for_action(&format!("app.{name}"), accels);
                }
            };
            add("preferences", &["<Control>comma"], {
                let (app, win) = (app.clone(), win.clone());
                Box::new(move || {
                    app.activate();
                    if let Some(w) = win.borrow().clone() {
                        prefs::present(&w);
                    }
                })
            });
            add("about", &[], {
                let win = win.clone();
                Box::new(move || {
                    let d = adw::AboutDialog::builder()
                        .application_name("FeedRSS")
                        .application_icon(APP_ID)
                        .version(env!("CARGO_PKG_VERSION"))
                        .developer_name("FeedRSS")
                        .license_type(gtk::License::Gpl30)
                        .website("https://github.com/ankister/feedrss")
                        .issue_url("https://github.com/ankister/feedrss/issues")
                        .comments("Lecteur de flux pour FreshRSS : catégories, lu / non lu, favoris, lecture dans l'application, partage et « lire plus tard » avec Karakeep.")
                        .build();
                    let parent = win.borrow().as_ref().map(|w| w.window.clone());
                    d.present(parent.as_ref());
                })
            });
            add("quit", &["<Control>q"], {
                let (app, win) = (app.clone(), win.clone());
                Box::new(move || match win.borrow().as_ref() {
                    Some(w) => w.window.close(),
                    None => app.quit(),
                })
            });
            add("check-updates", &[], {
                let (app, win) = (app.clone(), win.clone());
                Box::new(move || {
                    app.activate();
                    if let Some(w) = win.borrow().clone() {
                        updates::check(&w, true);
                    }
                })
            });
            add("activate", &[], {
                let app = app.clone();
                Box::new(move || app.activate())
            });
            app.set_accels_for_action("win.find", &["<Control>f"]);
            app.set_accels_for_action("win.toggle-sidebar", &["F9"]);
            app.set_accels_for_action("win.show-help-overlay", &["<Control>question"]);
        }
    });

    app.connect_activate({
        let cfg = cfg.clone();
        let win = win.clone();
        move |app| {
            if win.borrow().is_none() {
                let w = Win::new(app, cfg.clone());
                let b = gtk::Builder::from_string(SHORTCUTS);
                if let Some(o) = b.object::<gtk::ShortcutsWindow>("help_overlay") {
                    #[allow(deprecated)]
                    w.window.set_help_overlay(Some(&o));
                }
                // recherche discrète d'une mise à jour, quelques secondes après l'ouverture
                if cfg.borrow().check_updates {
                    let weak = Rc::downgrade(&w);
                    glib::timeout_add_seconds_local_once(5, move || {
                        if let Some(w) = weak.upgrade() {
                            updates::check(&w, false);
                        }
                    });
                }
                *win.borrow_mut() = Some(w);
            }
            if let Some(w) = win.borrow().as_ref() {
                w.window.present();
            }
        }
    });

    let code = app.run();
    updates::restart_if_requested();
    code
}
