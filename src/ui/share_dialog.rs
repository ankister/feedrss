//! Partage d'un article : texte modifiable, puis ouverture de la fenêtre de publication de chaque réseau.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::gdk;

use super::Win;
use crate::api::Item;
use crate::share::{apply, clean_instance, Network, NETS};

struct NetRow {
    net: &'static Network,
    row: adw::ActionRow,
    btn: gtk::Button,
}

struct Share {
    win: Rc<Win>,
    it: Item,
    fmt: adw::EntryRow,
    save_fmt: gtk::Button,
    text: gtk::TextView,
    rows: Vec<NetRow>,
    inst: RefCell<String>,
}

impl Share {
    fn msg(&self) -> String {
        let b = self.text.buffer();
        b.text(&b.start_iter(), &b.end_iter(), false).to_string()
    }

    fn refresh(&self) {
        let t = self.msg();
        let inst = self.inst.borrow().clone();
        for r in &self.rows {
            let n = r.net.length(&t);
            let too_long = n > r.net.max;
            r.row.set_subtitle(&format!("{n} / {} caractères{}", r.net.max, if too_long { " — trop long" } else { "" }));
            if too_long {
                r.row.add_css_class("error");
            } else {
                r.row.remove_css_class("error");
            }
            r.btn.set_sensitive(!t.trim().is_empty() && !too_long && !r.net.href(&t, &inst).is_empty());
            let tip = if r.net.name == "Mastodon" && inst.is_empty() {
                "Indique d'abord ton instance Mastodon".to_string()
            } else if too_long {
                format!("Trop long pour {}", r.net.name)
            } else {
                format!("Ouvre {} avec ce texte", r.net.name)
            };
            r.btn.set_tooltip_text(Some(&tip));
        }
        self.save_fmt.set_sensitive(self.fmt.text() != self.win.cfg.borrow().share_template);
    }
}

pub fn present(win: &Rc<Win>, it: &Item) {
    let cfg = win.cfg.borrow().clone();
    let d = adw::Dialog::builder().title("Partager l'article").content_width(560).content_height(640).build();
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());
    let page = adw::PreferencesPage::new();

    let short_link: String = it.link.trim_start_matches("https://").trim_start_matches("http://").chars().take(70).collect();
    let g = adw::PreferencesGroup::builder()
        .title(gtk::glib::markup_escape_text(&it.title).as_str())
        .description(gtk::glib::markup_escape_text(&format!("{} · {short_link}", it.source)).as_str())
        .build();
    let fmt = adw::EntryRow::builder().title("Format  ({titre}, {lien}, {source}, \\n pour une nouvelle ligne)").build();
    fmt.set_text(&cfg.share_template);
    let save_fmt = gtk::Button::builder()
        .label("Par défaut")
        .valign(gtk::Align::Center)
        .tooltip_text("Enregistrer ce format pour les prochains partages")
        .sensitive(false)
        .build();
    save_fmt.add_css_class("flat");
    fmt.add_suffix(&save_fmt);
    g.add(&fmt);
    page.add(&g);

    let gt = adw::PreferencesGroup::builder().title("Message").build();
    let text = gtk::TextView::builder().wrap_mode(gtk::WrapMode::WordChar).top_margin(10).bottom_margin(10).left_margin(12).right_margin(12).build();
    text.add_css_class("card");
    text.set_size_request(-1, 110);
    text.buffer().set_text(&apply(&cfg.share_template, it));
    gt.add(&text);
    let copy = gtk::Button::builder().label("Copier le texte").halign(gtk::Align::End).margin_top(8).build();
    copy.add_css_class("flat");
    gt.add(&copy);
    page.add(&gt);

    let gn = adw::PreferencesGroup::builder()
        .title("Publier")
        .description("Le réseau s'ouvre dans ton navigateur avec ce texte : tu valides (ou retouches) là-bas.")
        .build();
    let mut rows = Vec::new();
    let mut inst_row = None;
    for net in NETS.iter() {
        if !cfg.share_networks.iter().any(|n| n == net.name) {
            continue;
        }
        let row = adw::ActionRow::builder().title(net.name).build();
        let btn = gtk::Button::builder().label(format!("Publier sur {}", net.name)).valign(gtk::Align::Center).build();
        btn.add_css_class("suggested-action");
        row.add_suffix(&btn);
        gn.add(&row);
        if net.name == "Mastodon" {
            let r = adw::EntryRow::builder().title("Instance Mastodon (ex. mastodon.social)").build();
            r.set_text(&clean_instance(&cfg.mastodon_instance));
            gn.add(&r);
            inst_row = Some(r);
        }
        rows.push(NetRow { net, row, btn });
    }
    page.add(&gn);
    tv.set_content(Some(&page));
    d.set_child(Some(&tv));

    let s = Rc::new(Share {
        win: win.clone(),
        it: it.clone(),
        fmt: fmt.clone(),
        save_fmt: save_fmt.clone(),
        text: text.clone(),
        rows,
        inst: RefCell::new(clean_instance(&cfg.mastodon_instance)),
    });

    // les signaux gardent une référence faible : la fenêtre de partage possède `Share`
    macro_rules! weak {
        ($s:ident, $body:expr) => {{
            let w = Rc::downgrade(&$s);
            move |x| {
                if let Some($s) = w.upgrade() {
                    #[allow(clippy::redundant_closure_call)]
                    ($body)(x)
                }
            }
        }};
    }
    text.buffer().connect_changed(weak!(s, |_| s.refresh()));
    fmt.connect_changed(weak!(s, |e: &adw::EntryRow| {
        s.text.buffer().set_text(&apply(&e.text(), &s.it));
        s.refresh();
    }));
    save_fmt.connect_clicked(weak!(s, |_| {
            {
                let mut c = s.win.cfg.borrow_mut();
                let t = s.fmt.text().trim().to_string();
                c.share_template = if t.is_empty() { "{titre} - {lien}".into() } else { t };
                c.save();
            }
            s.win.toast("Format enregistré pour les prochains partages ✓", 3);
            s.refresh();
    }));
    if let Some(r) = inst_row {
        r.connect_changed(weak!(s, |e: &adw::EntryRow| {
            let v = clean_instance(&e.text());
            *s.inst.borrow_mut() = v.clone();
            let mut c = s.win.cfg.borrow_mut();
            c.mastodon_instance = v;
            c.save();
            drop(c);
            s.refresh();
        }));
    }
    for r in &s.rows {
        let net = r.net;
        r.btn.connect_clicked(weak!(s, |_| {
            let url = net.href(&s.msg(), &s.inst.borrow());
            if !url.is_empty() {
                s.win.launch(&url);
            }
        }));
    }
    copy.connect_clicked(weak!(s, |_| {
        if let Some(d) = gdk::Display::default() {
            d.clipboard().set_text(&s.msg());
            s.win.toast("Texte copié ✓", 3);
        }
    }));
    s.refresh();
    let keep = RefCell::new(Some(s));
    d.connect_closed(move |_| {
        keep.borrow_mut().take();
    });
    d.present(Some(&win.window));
}
