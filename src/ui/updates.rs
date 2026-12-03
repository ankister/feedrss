//! Mise à jour depuis GitHub : bannière, fenêtre de confirmation, installation, redémarrage.

use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

use adw::prelude::*;
use gtk::glib;

use super::{run, Win};
use crate::config::cache_dir;
use crate::update::{self, Release, CURRENT};

/// Relancer le programme quand l'application se ferme (voir `ui::main`).
pub static RESTART: AtomicBool = AtomicBool::new(false);

/// Recherche une mise à jour. `manual` : demandée par l'utilisateur, on répond toujours.
pub fn check(win: &Rc<Win>, manual: bool) {
    let (w1, w2) = (win.clone(), win.clone());
    run(
        update::check,
        move |rel| match rel {
            Some(r) => {
                let skipped = w1.cfg.borrow().skipped_version == r.version;
                *w1.update.borrow_mut() = Some(r);
                if manual {
                    show_banner(&w1);
                    dialog(&w1);
                } else if !skipped {
                    show_banner(&w1);
                }
            }
            None => {
                if manual {
                    w1.toast(&format!("FeedRSS est à jour (version {CURRENT})"), 3);
                }
            }
        },
        move |m| {
            if manual {
                w2.toast(&m, 5);
            }
        },
    );
}

fn show_banner(win: &Rc<Win>) {
    let Some(r) = win.update.borrow().clone() else { return };
    win.banner.set_title(&format!("FeedRSS {} est disponible", r.version));
    win.banner.set_button_label(Some("Mettre à jour"));
    win.banner.set_revealed(true);
}

pub(super) fn dialog(win: &Rc<Win>) {
    let Some(r) = win.update.borrow().clone() else { return };
    let mut body = format!("Version installée : {CURRENT}");
    if !r.notes.is_empty() {
        body.push_str("\n\n");
        body.push_str(&r.notes);
    }
    if r.rpm.is_none() {
        body.push_str(&format!("\n\nCette version ne contient pas de paquet pour {} : ouvre la page GitHub.", std::env::consts::ARCH));
    }
    let d = adw::AlertDialog::new(Some(&format!("FeedRSS {} est disponible", r.version)), Some(&body));
    d.add_response("later", "Plus tard");
    d.add_response("skip", "Ignorer cette version");
    d.add_response("page", "Voir sur GitHub");
    d.add_response("install", "Installer");
    d.set_response_appearance("install", adw::ResponseAppearance::Suggested);
    d.set_response_enabled("install", r.rpm.is_some());
    d.set_default_response(Some(if r.rpm.is_some() { "install" } else { "page" }));
    d.set_close_response("later");
    let w = win.clone();
    d.connect_response(None, move |_, resp| match resp {
        "install" => install(&w, r.clone()),
        "page" => w.launch(&r.page),
        "skip" => {
            {
                let mut c = w.cfg.borrow_mut();
                c.skipped_version = r.version.clone();
                c.save();
            }
            w.banner.set_revealed(false);
        }
        _ => {}
    });
    d.present(Some(&win.window));
}

fn install(win: &Rc<Win>, rel: Release) {
    win.banner.set_title(&format!("Téléchargement et installation de FeedRSS {}…", rel.version));
    win.banner.set_button_label(None);
    win.banner.set_revealed(true);
    let dir = cache_dir().join("updates");
    let (w1, w2) = (win.clone(), win.clone());
    let version = rel.version.clone();
    run(
        move || {
            let path = update::download(&rel, &dir)?;
            update::install(&path)?;
            let _ = std::fs::remove_file(&path);
            Ok(())
        },
        move |_| {
            w1.banner.set_revealed(false);
            *w1.update.borrow_mut() = None;
            let d = adw::AlertDialog::new(
                Some("Mise à jour installée"),
                Some(&format!("FeedRSS {version} est installé. Redémarrer maintenant pour l'utiliser ?")),
            );
            d.add_response("later", "Plus tard");
            d.add_response("restart", "Redémarrer");
            d.set_response_appearance("restart", adw::ResponseAppearance::Suggested);
            d.set_default_response(Some("restart"));
            d.set_close_response("later");
            let w = w1.clone();
            d.connect_response(None, move |_, r| {
                if r == "restart" {
                    RESTART.store(true, Ordering::SeqCst);
                    w.window.close();
                }
            });
            d.present(Some(&w1.window));
        },
        move |m| {
            show_banner(&w2);
            w2.toast(&m, 8);
        },
    );
}

/// Après la fermeture : remplace le processus par la nouvelle version.
pub fn restart_if_requested() {
    if !RESTART.load(Ordering::SeqCst) {
        return;
    }
    use std::os::unix::process::CommandExt;
    let err = std::process::Command::new(update::installed_binary()).exec();
    glib::g_warning!("feedrss", "redémarrage impossible : {err}");
}
