//! Préférences : compte FreshRSS, affichage, actualisation, partage, Karakeep.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use super::{run, Win};
use crate::api::{FreshRss, Karakeep};
use crate::config::{Config, SecretStore, Service, NETWORKS};

struct Prefs {
    win: Rc<Win>,
    changed_account: Cell<bool>,
    url: adw::EntryRow,
    user: adw::EntryRow,
    pw: adw::PasswordEntryRow,
    insecure: adw::SwitchRow,
    test_row: adw::ActionRow,
    kk_url: adw::EntryRow,
    kk_key: adw::PasswordEntryRow,
    kk_list: adw::EntryRow,
    kk_tags: adw::EntryRow,
    kk_ins: adw::SwitchRow,
    kk_test: adw::ActionRow,
}

fn entry(title: &str, text: &str) -> adw::EntryRow {
    let e = adw::EntryRow::builder().title(title).build();
    e.set_text(text);
    e
}

fn password(title: &str, text: &str) -> adw::PasswordEntryRow {
    let e = adw::PasswordEntryRow::builder().title(title).build();
    e.set_text(text);
    e
}

fn switch_row(title: &str, subtitle: Option<&str>, active: bool) -> adw::SwitchRow {
    adw::SwitchRow::builder().title(title).subtitle(subtitle.unwrap_or("")).active(active).build()
}

/// Interrupteur relié directement à un réglage.
fn switch(win: &Rc<Win>, title: &str, subtitle: Option<&str>, get: fn(&Config) -> bool, set: fn(&mut Config, bool)) -> adw::SwitchRow {
    let r = switch_row(title, subtitle, get(&win.cfg.borrow()));
    let cfg = win.cfg.clone();
    r.connect_active_notify(move |w| set(&mut cfg.borrow_mut(), w.is_active()));
    r
}

#[allow(clippy::too_many_arguments)]
fn spin(win: &Rc<Win>, title: &str, subtitle: Option<&str>, lo: f64, hi: f64, step: f64, get: fn(&Config) -> i64, set: fn(&mut Config, i64)) -> adw::SpinRow {
    let r = adw::SpinRow::with_range(lo, hi, step);
    r.set_title(title);
    r.set_subtitle(subtitle.unwrap_or(""));
    r.set_value(get(&win.cfg.borrow()) as f64);
    let cfg = win.cfg.clone();
    r.connect_value_notify(move |w| set(&mut cfg.borrow_mut(), w.value() as i64));
    r
}

fn test_button(row: &adw::ActionRow) -> gtk::Button {
    let b = gtk::Button::builder().label("Tester").valign(gtk::Align::Center).build();
    row.add_suffix(&b);
    b
}

pub fn present(win: &Rc<Win>) {
    let cfg = win.cfg.borrow().clone();
    let d = adw::PreferencesDialog::builder().title("Préférences").search_enabled(false).build();

    // ---------------- compte
    let p = adw::PreferencesPage::builder().title("Compte").icon_name("system-users-symbolic").build();
    let g = adw::PreferencesGroup::builder()
        .title("Serveur FreshRSS")
        .description("Le mot de passe d'API se définit dans FreshRSS → Profil → Gestion de l'API (l'accès par API doit être activé par l'administrateur). Il est rangé dans le trousseau GNOME.")
        .build();
    let url = entry("Adresse de FreshRSS", &cfg.url);
    url.set_input_purpose(gtk::InputPurpose::Url);
    let user = entry("Utilisateur", &cfg.user);
    let pw = password("Mot de passe d'API", &cfg.get_secret(Service::FreshRss));
    let insecure = switch_row("Accepter un certificat auto-signé", None, cfg.insecure);
    g.add(&url);
    g.add(&user);
    g.add(&pw);
    g.add(&insecure);
    let test_row = adw::ActionRow::builder().title("Tester la connexion").subtitle("Vérifie l'adresse et les identifiants").build();
    let tb = test_button(&test_row);
    g.add(&test_row);
    p.add(&g);
    d.add(&p);

    // ---------------- affichage
    let p = adw::PreferencesPage::builder().title("Affichage").icon_name("preferences-desktop-appearance-symbolic").build();
    let g = adw::PreferencesGroup::builder().title("Liste des articles").build();
    g.add(&switch(win, "Affichage compact", Some("Une ligne par article, comme dans FreshRSS"), |c| c.compact, |c, v| c.compact = v));
    g.add(&switch(win, "Vignettes", Some("Image de l'article dans la liste détaillée"), |c| c.show_images, |c, v| c.show_images = v));
    g.add(&switch(win, "Plus anciens d'abord", None, |c| c.oldest_first, |c, v| c.oldest_first = v));
    g.add(&spin(win, "Articles chargés à la fois", Some("La suite se charge en arrivant en bas de la liste"), 10.0, 100.0, 10.0, |c| c.page_size, |c, v| c.page_size = v));
    p.add(&g);
    let g = adw::PreferencesGroup::builder().title("Lecture").build();
    g.add(&switch(win, "Marquer comme lu à l'ouverture", None, |c| c.mark_on_open, |c, v| c.mark_on_open = v));
    g.add(&spin(win, "Taille du texte (%)", None, 70.0, 160.0, 5.0, |c| c.font_scale, |c, v| c.font_scale = v));
    p.add(&g);
    let g = adw::PreferencesGroup::builder().title("Actualisation").build();
    g.add(&spin(win, "Actualiser toutes les (minutes)", None, 2.0, 240.0, 1.0, |c| c.refresh_minutes, |c, v| c.refresh_minutes = v));
    g.add(&switch(win, "Notification des nouveaux articles", Some("Quand la fenêtre n'est pas au premier plan"), |c| c.notify, |c, v| c.notify = v));
    p.add(&g);
    let g = adw::PreferencesGroup::builder().title("Mises à jour").description("Les nouvelles versions sont publiées sur GitHub (ankister/feedrss).").build();
    g.add(&switch(win, "Rechercher les mises à jour au démarrage", None, |c| c.check_updates, |c, v| c.check_updates = v));
    let vr = adw::ActionRow::builder().title(format!("Version installée : {}", crate::update::CURRENT)).build();
    let vb = gtk::Button::builder().label("Rechercher maintenant").valign(gtk::Align::Center).build();
    {
        let w = Rc::downgrade(win);
        vb.connect_clicked(move |_| {
            if let Some(w) = w.upgrade() {
                super::check_updates(&w, true);
            }
        });
    }
    vr.add_suffix(&vb);
    g.add(&vr);
    p.add(&g);
    d.add(&p);

    // ---------------- partage & Karakeep
    let p = adw::PreferencesPage::builder().title("Partage").icon_name("emblem-shared-symbolic").build();
    let g = adw::PreferencesGroup::builder().title("Partage sur les réseaux").description("Le texte reste modifiable à chaque partage.").build();
    let fmt = entry("Format du texte ({titre}, {lien}, {source}, \\n)", &cfg.share_template);
    {
        let c = win.cfg.clone();
        fmt.connect_changed(move |e| {
            let t = e.text();
            c.borrow_mut().share_template = if t.is_empty() { "{titre} - {lien}".into() } else { t.to_string() };
        });
    }
    g.add(&fmt);
    for n in NETWORKS {
        let r = switch_row(n, None, cfg.share_networks.iter().any(|x| x == n));
        let c = win.cfg.clone();
        r.connect_active_notify(move |w| {
            let mut c = c.borrow_mut();
            let on = w.is_active();
            let cur = c.share_networks.clone();
            c.share_networks = NETWORKS.iter().filter(|x| if **x == n { on } else { cur.iter().any(|y| y == *x) }).map(|x| x.to_string()).collect();
        });
        g.add(&r);
    }
    let inst = entry("Instance Mastodon (ex. mastodon.social)", &cfg.mastodon_instance);
    {
        let c = win.cfg.clone();
        inst.connect_changed(move |e| c.borrow_mut().mastodon_instance = e.text().trim().to_string());
    }
    g.add(&inst);
    p.add(&g);
    let g = adw::PreferencesGroup::builder()
        .title("Karakeep — lire plus tard")
        .description("Laisser vide pour masquer le bouton. Clé d'API : Karakeep → Paramètres → Clés d'API.")
        .build();
    let kk_url = entry("Adresse de Karakeep", &cfg.karakeep_url);
    kk_url.set_input_purpose(gtk::InputPurpose::Url);
    let kk_key = password("Clé d'API", &cfg.get_secret(Service::Karakeep));
    let kk_list = entry("Ranger dans la liste (facultatif)", &cfg.karakeep_list);
    let kk_tags = entry("Tags ajoutés (facultatif, séparés par des virgules)", &cfg.karakeep_tags);
    let kk_ins = switch_row("Accepter un certificat auto-signé", None, cfg.karakeep_insecure);
    g.add(&kk_url);
    g.add(&kk_key);
    g.add(&kk_list);
    g.add(&kk_tags);
    g.add(&kk_ins);
    g.add(&switch(win, "Marquer comme lu après l'ajout", None, |c| c.karakeep_read, |c, v| c.karakeep_read = v));
    let kk_test = adw::ActionRow::builder().title("Tester Karakeep").build();
    let kb = test_button(&kk_test);
    g.add(&kk_test);
    p.add(&g);
    d.add(&p);

    let s = Rc::new(Prefs {
        win: win.clone(),
        changed_account: Cell::new(false),
        url,
        user,
        pw,
        insecure,
        test_row,
        kk_url,
        kk_key,
        kk_list,
        kk_tags,
        kk_ins,
        kk_test,
    });

    // les signaux gardent une référence faible : la fenêtre des préférences possède `Prefs`
    let dirty = {
        let w = Rc::downgrade(&s);
        move || {
            if let Some(s) = w.upgrade() {
                s.changed_account.set(true)
            }
        }
    };
    for e in [&s.url, &s.user, &s.kk_url, &s.kk_list, &s.kk_tags] {
        let f = dirty.clone();
        e.connect_changed(move |_| f());
    }
    for e in [&s.pw, &s.kk_key] {
        let f = dirty.clone();
        e.connect_changed(move |_| f());
    }
    for e in [&s.insecure, &s.kk_ins] {
        let f = dirty.clone();
        e.connect_active_notify(move |_| f());
    }

    tb.connect_clicked({
        let w = Rc::downgrade(&s);
        move |btn| {
            let Some(s) = w.upgrade() else { return };
            btn.set_sensitive(false);
            s.test_row.set_subtitle("Connexion…");
            let c = FreshRss::new(&s.url.text(), &s.user.text(), &s.pw.text(), s.insecure.is_active());
            let (b1, b2, r1, r2) = (btn.clone(), btn.clone(), s.test_row.clone(), s.test_row.clone());
            run(
                move || c.test(),
                move |m| {
                    b1.set_sensitive(true);
                    r1.set_subtitle(&format!("✓ {}", glib::markup_escape_text(&m)));
                },
                move |m| {
                    b2.set_sensitive(true);
                    r2.set_subtitle(&format!("✗ {}", glib::markup_escape_text(&m)));
                },
            );
        }
    });
    kb.connect_clicked({
        let w = Rc::downgrade(&s);
        move |btn| {
            let Some(s) = w.upgrade() else { return };
            btn.set_sensitive(false);
            s.kk_test.set_subtitle("Connexion…");
            let k = Karakeep::new(&s.kk_url.text(), &s.kk_key.text(), "", "", s.kk_ins.is_active());
            let (b1, b2, r1, r2) = (btn.clone(), btn.clone(), s.kk_test.clone(), s.kk_test.clone());
            run(
                move || {
                    if !k.configured() {
                        return Err(crate::api::ApiError("Adresse ou clé d'API manquante".into()));
                    }
                    k.test()
                },
                move |m| {
                    b1.set_sensitive(true);
                    r1.set_subtitle(&format!("✓ {}", glib::markup_escape_text(&m)));
                },
                move |m| {
                    b2.set_sensitive(true);
                    r2.set_subtitle(&format!("✗ {}", glib::markup_escape_text(&m)));
                },
            );
        }
    });

    let keep = RefCell::new(Some(s));
    d.connect_closed(move |_| {
        if let Some(s) = keep.borrow_mut().take() {
            s.on_closed();
        }
    });
    d.present(Some(&win.window));
}

impl Prefs {
    fn on_closed(&self) {
        let win = &self.win;
        let changed = self.changed_account.get();
        if changed {
            let where_ = {
                let mut c = win.cfg.borrow_mut();
                c.url = self.url.text().trim().to_string();
                c.user = self.user.text().trim().to_string();
                c.insecure = self.insecure.is_active();
                c.karakeep_url = self.kk_url.text().trim().to_string();
                c.karakeep_list = self.kk_list.text().trim().to_string();
                c.karakeep_tags = self.kk_tags.text().trim().to_string();
                c.karakeep_insecure = self.kk_ins.is_active();
                let w = c.set_secret(Service::FreshRss, &self.pw.text());
                c.set_secret(Service::Karakeep, &self.kk_key.text());
                w
            };
            if where_ == SecretStore::File {
                win.toast("Trousseau indisponible : secrets enregistrés dans un fichier protégé", 5);
            }
        }
        win.cfg.borrow().save();
        if changed {
            win.reconnect();
        } else {
            win.schedule();
            let compact = win.cfg.borrow().compact;
            if win.compact_btn.is_active() != compact {
                win.compact_btn.set_active(compact); // déclenche on_compact
            } else {
                win.on_compact();
            }
            win.render_view();
        }
    }
}
