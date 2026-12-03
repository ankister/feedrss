//! Fenêtre principale : abonnements | liste des articles | lecture.

use std::cell::{Ref, RefCell, RefMut};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio, glib, pango};
use webkit::prelude::*;

use super::images::ImageCache;
use super::run;
use crate::api::{Feed, FreshRss, Item, Karakeep, Page, Tree};
use crate::article;
use crate::config::{Config, Service, APP_ID};

const APP_CSS: &str = r#"
.articles row.art { border-bottom: 1px solid alpha(currentColor, .07); }
.articles row.art .t { font-weight: 700; }
.articles row.art.read .t { font-weight: 400; opacity: .62; }
.articles row.art.read .ex, .articles row.art.read .thumbbox { opacity: .55; }
.articles row.art .dot { min-width: 8px; min-height: 8px; border-radius: 99px; background: @accent_bg_color; }
.articles row.art.read .dot { background: transparent; }
.articles row.art .ex { font-size: 0.92em; }
.star { color: alpha(currentColor, .45); min-height: 22px; min-width: 22px; padding: 0; font-size: 15px; }
.star.on { color: #e5a50a; }
.thumbbox { border-radius: 8px; }
.count { font-size: 0.75em; font-weight: 700; padding: 1px 7px; border-radius: 99px; background: alpha(currentColor, .08); min-width: 12px; min-height: 0; }
.navigation-sidebar row:selected .count { background: alpha(@accent_color, .2); color: @accent_color; }
.twisty { min-width: 22px; min-height: 22px; padding: 0; margin-right: -4px; }
.favicon { border-radius: 4px; }
"#;

/// Largeur de la liste en affichage compact, pour laisser de la place aux titres.
const COMPACT_PANE: i32 = 560;

#[derive(Clone)]
enum Star {
    Button(gtk::Button),
    Label(gtk::Label),
}

#[derive(Clone)]
struct RowRef {
    row: gtk::ListBoxRow,
    star: Star,
}

#[derive(Default)]
struct State {
    client: Option<FreshRss>,
    kk: Option<Karakeep>,
    tree: Option<Tree>,
    items: Vec<Item>,
    ids: HashSet<String>,
    rows: HashMap<String, RowRef>,
    row_ids: HashMap<gtk::ListBoxRow, String>,
    side_ids: HashMap<gtk::ListBoxRow, String>,
    cont: Option<String>,
    loading: bool,
    loaded_at: Option<String>,
    sel: Option<String>,
    query: String,
    /// numéro de chargement : une réponse d'un ancien filtre est ignorée
    gen: u64,
    /// id → lu, en attente d'envoi groupé
    pending: HashMap<String, bool>,
    flush_src: Option<glib::SourceId>,
    timer: Option<glib::SourceId>,
    last_unread: Option<i64>,
    stream: String,
    narrow: bool,
    pane_before: Option<i32>,
}

pub struct Win {
    pub window: adw::ApplicationWindow,
    app: adw::Application,
    pub cfg: Rc<RefCell<Config>>,
    st: RefCell<State>,
    images: Rc<ImageCache>,
    toasts: adw::ToastOverlay,
    split: adw::OverlaySplitView,
    side_unread_btn: gtk::ToggleButton,
    side_list: gtk::ListBox,
    side_sw: gtk::ScrolledWindow,
    side_btn: gtk::ToggleButton,
    title: adw::WindowTitle,
    refresh_btn: gtk::Button,
    readall_btn: gtk::Button,
    pub compact_btn: gtk::ToggleButton,
    f_unread: gtk::ToggleButton,
    search_btn: gtk::ToggleButton,
    search: gtk::SearchEntry,
    paned: gtk::Paned,
    list: gtk::ListBox,
    list_sw: gtk::ScrolledWindow,
    b_star: gtk::Button,
    b_read: gtk::Button,
    b_later: gtk::Button,
    b_share: gtk::Button,
    b_open: gtk::Button,
    b_prev: gtk::Button,
    b_next: gtk::Button,
    web: webkit::WebView,
    pub(super) banner: adw::Banner,
    pub(super) update: RefCell<Option<crate::update::Release>>,
}

fn label(text: &str, classes: &[&str]) -> gtk::Label {
    let l = gtk::Label::new(Some(text));
    l.set_xalign(0.0);
    for c in classes {
        l.add_css_class(c);
    }
    l
}

fn favicon(name: &str, size: i32) -> adw::Avatar {
    let a = adw::Avatar::new(size, Some(if name.is_empty() { "?" } else { name }), true);
    a.add_css_class("favicon");
    a
}

fn status(title: &str, icon: &str) -> adw::StatusPage {
    let s = adw::StatusPage::builder().title(title).icon_name(icon).build();
    s.add_css_class("compact");
    s
}

fn plural(n: i64, one: &str, many: &str) -> String {
    if n == 1 {
        format!("{n} {one}")
    } else {
        format!("{n} {many}")
    }
}

impl Win {
    pub fn new(app: &adw::Application, cfg: Rc<RefCell<Config>>) -> Rc<Self> {
        let c = cfg.borrow().clone();
        let window = adw::ApplicationWindow::builder().application(app).title("FeedRSS").default_width(c.width).default_height(c.height).build();
        window.set_size_request(360, 420);
        if c.maximized {
            window.maximize();
        }

        let toasts = adw::ToastOverlay::new();
        let split = adw::OverlaySplitView::builder().min_sidebar_width(230.0).max_sidebar_width(300.0).sidebar_width_fraction(0.2).build();
        toasts.set_child(Some(&split));
        window.set_content(Some(&toasts));

        // --- volet des abonnements
        let side = adw::ToolbarView::new();
        let sh = adw::HeaderBar::builder().show_end_title_buttons(false).build();
        sh.set_title_widget(Some(&adw::WindowTitle::new("Abonnements", "")));
        let side_unread_btn = gtk::ToggleButton::builder().icon_name("mail-unread-symbolic").tooltip_text("N'afficher que les abonnements avec des non lus").build();
        sh.pack_end(&side_unread_btn);
        side.add_top_bar(&sh);
        let side_list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::Single).build();
        side_list.add_css_class("navigation-sidebar");
        let side_sw = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&side_list).build();
        side.set_content(Some(&side_sw));
        split.set_sidebar(Some(&side));

        // --- contenu : barre d'outils + liste | lecture
        let content = adw::ToolbarView::new();
        let hb = adw::HeaderBar::new();
        let side_btn = gtk::ToggleButton::builder().icon_name("sidebar-show-symbolic").tooltip_text("Abonnements (F9)").active(true).build();
        side_btn.bind_property("active", &split, "show-sidebar").bidirectional().sync_create().build();
        hb.pack_start(&side_btn);
        let title = adw::WindowTitle::new("FeedRSS", "");
        hb.set_title_widget(Some(&title));

        let menu = gio::Menu::new();
        let view = gio::Menu::new();
        view.append(Some("Affichage compact"), Some("win.compact"));
        view.append(Some("Tout marquer comme lu"), Some("win.read-all"));
        view.append(Some("Actualiser"), Some("win.refresh"));
        menu.append_section(None, &view);
        let sec = gio::Menu::new();
        sec.append(Some("Préférences"), Some("app.preferences"));
        sec.append(Some("Raccourcis clavier"), Some("win.show-help-overlay"));
        sec.append(Some("Rechercher des mises à jour"), Some("app.check-updates"));
        sec.append(Some("À propos de FeedRSS"), Some("app.about"));
        menu.append_section(None, &sec);
        hb.pack_end(&gtk::MenuButton::builder().icon_name("open-menu-symbolic").menu_model(&menu).tooltip_text("Menu principal").primary(true).build());
        let refresh_btn = gtk::Button::builder().icon_name("view-refresh-symbolic").tooltip_text("Actualiser (r)").build();
        hb.pack_end(&refresh_btn);
        let readall_btn = gtk::Button::builder().icon_name("object-select-symbolic").tooltip_text("Tout marquer comme lu dans ce flux").build();
        hb.pack_end(&readall_btn);
        let compact_btn = gtk::ToggleButton::builder().icon_name("view-list-symbolic").tooltip_text("Affichage compact (une ligne par article)").active(c.compact).build();
        hb.pack_end(&compact_btn);
        let filt = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        filt.add_css_class("linked");
        let f_unread = gtk::ToggleButton::builder().label("Non lus").active(c.unread_only).build();
        let f_all = gtk::ToggleButton::builder().label("Tous").group(&f_unread).active(!c.unread_only).build();
        filt.append(&f_unread);
        filt.append(&f_all);
        hb.pack_end(&filt);
        let search_btn = gtk::ToggleButton::builder().icon_name("system-search-symbolic").tooltip_text("Rechercher dans la liste (Ctrl+F)").build();
        hb.pack_end(&search_btn);
        content.add_top_bar(&hb);

        let search_bar = gtk::SearchBar::new();
        let search = gtk::SearchEntry::builder().placeholder_text("Rechercher dans les articles chargés…").hexpand(true).build();
        search_bar.set_child(Some(&adw::Clamp::builder().maximum_size(520).child(&search).build()));
        search_bar.connect_entry(&search);
        search_btn.bind_property("active", &search_bar, "search-mode-enabled").bidirectional().sync_create().build();
        content.add_top_bar(&search_bar);
        // mise à jour disponible (voir ui/updates.rs)
        let banner = adw::Banner::builder().revealed(false).build();
        content.add_top_bar(&banner);

        let paned = gtk::Paned::builder()
            .orientation(gtk::Orientation::Horizontal)
            .position(if c.compact { c.pane.max(COMPACT_PANE) } else { c.pane })
            .shrink_start_child(false)
            .shrink_end_child(false)
            .wide_handle(false)
            .build();
        // liste
        let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::Single).build();
        list.add_css_class("articles");
        list.set_placeholder(Some(&status("Chargement…", "content-loading-symbolic")));
        let list_sw = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).width_request(300).child(&list).build();
        paned.set_start_child(Some(&list_sw));
        // lecture
        let right = gtk::Box::builder().orientation(gtk::Orientation::Vertical).width_request(380).build();
        let vbar = gtk::Box::builder().spacing(6).margin_start(10).margin_end(10).margin_top(6).margin_bottom(6).build();
        let flat = |tip: &str| {
            let b = gtk::Button::builder().tooltip_text(tip).build();
            b.add_css_class("flat");
            b
        };
        let b_star = flat("Favori (s)");
        let b_read = flat("Lu / non lu (m)");
        let b_later = flat("Lire plus tard dans Karakeep (l)");
        let b_share = flat("Partager sur les réseaux (p)");
        for b in [&b_star, &b_read, &b_later, &b_share] {
            vbar.append(b);
        }
        vbar.append(&gtk::Box::builder().hexpand(true).build());
        let b_prev = flat("Article précédent (k)");
        b_prev.set_icon_name("go-up-symbolic");
        let b_next = flat("Article suivant (j)");
        b_next.set_icon_name("go-down-symbolic");
        vbar.append(&b_prev);
        vbar.append(&b_next);
        let b_open = flat("Ouvrir l'original dans le navigateur (o)");
        vbar.append(&b_open);
        right.append(&vbar);
        right.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let web = webkit::WebView::new();
        web.set_vexpand(true);
        web.set_hexpand(true);
        if let Some(st) = WebViewExt::settings(&web) {
            st.set_enable_javascript(false);
            st.set_auto_load_images(true);
            st.set_enable_developer_extras(false);
        }
        right.append(&web);
        paned.set_end_child(Some(&right));
        content.set_content(Some(&paned));
        split.set_content(Some(&content));

        let css = gtk::CssProvider::new();
        css.load_from_string(APP_CSS);
        if let Some(d) = gdk::Display::default() {
            gtk::style_context_add_provider_for_display(&d, &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
        }

        let w = Rc::new(Win {
            window,
            app: app.clone(),
            cfg,
            st: RefCell::new(State { stream: c.stream.clone(), ..Default::default() }),
            images: ImageCache::new(),
            toasts,
            split,
            side_unread_btn,
            side_list,
            side_sw,
            side_btn,
            title,
            refresh_btn,
            readall_btn,
            compact_btn,
            f_unread,
            search_btn,
            search,
            paned,
            list,
            list_sw,
            b_star,
            b_read,
            b_later,
            b_share,
            b_open,
            b_prev,
            b_next,
            web,
            banner,
            update: RefCell::new(None),
        });
        w.connect_signals();
        w.update_vbar();
        w.reconnect();
        w
    }

    fn s(&self) -> Ref<'_, State> {
        self.st.borrow()
    }

    fn m(&self) -> RefMut<'_, State> {
        self.st.borrow_mut()
    }

    fn connect_signals(self: &Rc<Self>) {
        macro_rules! on {
            ($w:ident => $body:expr) => {{
                let $w = Rc::downgrade(self);
                move || {
                    if let Some($w) = $w.upgrade() {
                        $body;
                    }
                }
            }};
        }
        self.side_unread_btn.connect_toggled({
            let f = on!(w => w.render_sidebar());
            move |_| f()
        });
        self.side_list.connect_row_activated({
            let w = Rc::downgrade(self);
            move |_, row| {
                if let Some(w) = w.upgrade() {
                    w.on_side_row(row)
                }
            }
        });
        self.refresh_btn.connect_clicked({
            let f = on!(w => w.refresh(true, false));
            move |_| f()
        });
        self.readall_btn.connect_clicked({
            let f = on!(w => w.on_read_all());
            move |_| f()
        });
        self.compact_btn.connect_toggled({
            let f = on!(w => w.on_compact());
            move |_| f()
        });
        self.f_unread.connect_toggled({
            let f = on!(w => w.on_filter());
            move |_| f()
        });
        self.search.connect_search_changed({
            let f = on!(w => w.on_search());
            move |_| f()
        });
        self.list.connect_row_activated({
            let w = Rc::downgrade(self);
            move |_, row| {
                if let Some(w) = w.upgrade() {
                    let id = w.s().row_ids.get(row).cloned();
                    if let Some(id) = id {
                        w.open_item(&id, false);
                    }
                }
            }
        });
        self.list_sw.connect_edge_reached({
            let w = Rc::downgrade(self);
            move |_, pos| {
                if pos == gtk::PositionType::Bottom {
                    if let Some(w) = w.upgrade() {
                        w.load_more()
                    }
                }
            }
        });
        for (b, f) in [
            (&self.b_star, Box::new(on!(w => w.toggle_star(None))) as Box<dyn Fn()>),
            (&self.b_read, Box::new(on!(w => w.toggle_read(None)))),
            (&self.b_later, Box::new(on!(w => w.read_later()))),
            (&self.b_share, Box::new(on!(w => w.share()))),
            (&self.b_open, Box::new(on!(w => w.open_original()))),
            (&self.b_prev, Box::new(on!(w => w.step(-1)))),
            (&self.b_next, Box::new(on!(w => w.step(1)))),
        ] {
            b.connect_clicked(move |_| f());
        }

        // tout lien cliqué dans l'article s'ouvre dans le navigateur
        self.web.connect_decide_policy({
            let w = Rc::downgrade(self);
            move |_, decision, kind| {
                if !matches!(kind, webkit::PolicyDecisionType::NavigationAction | webkit::PolicyDecisionType::NewWindowAction) {
                    return false;
                }
                let uri = decision
                    .downcast_ref::<webkit::NavigationPolicyDecision>()
                    .and_then(|d| d.navigation_action())
                    .and_then(|a| a.request())
                    .and_then(|r| r.uri())
                    .map(|u| u.to_string())
                    .unwrap_or_default();
                if uri.is_empty() || uri.starts_with("about:") {
                    return false;
                }
                decision.ignore();
                if let Some(w) = w.upgrade() {
                    w.launch(&uri);
                }
                true
            }
        });
        // pas de menu « recharger / inspecter »
        self.web.connect_context_menu(|_, _, _| true);
        self.banner.connect_button_clicked({
            let w = Rc::downgrade(self);
            move |_| {
                if let Some(w) = w.upgrade() {
                    super::updates::dialog(&w)
                }
            }
        });
        adw::StyleManager::default().connect_dark_notify({
            let f = on!(w => w.render_view());
            move |_| f()
        });

        // fenêtre étroite : les abonnements passent en volet superposé
        if let Ok(cond) = adw::BreakpointCondition::parse("max-width: 1000sp") {
            let bp = adw::Breakpoint::new(cond);
            bp.add_setter(&self.split, "collapsed", Some(&true.to_value()));
            for b in [&self.readall_btn, &self.refresh_btn] {
                bp.add_setter(b, "visible", Some(&false.to_value())); // restent accessibles par le menu
            }
            bp.add_setter(&self.compact_btn, "visible", Some(&false.to_value()));
            bp.connect_apply({
                let f = on!(w => w.set_narrow(true));
                move |_| f()
            });
            bp.connect_unapply({
                let f = on!(w => w.set_narrow(false));
                move |_| f()
            });
            self.window.add_breakpoint(bp);
        }

        self.window.connect_close_request({
            let w = Rc::downgrade(self);
            move |_| {
                if let Some(w) = w.upgrade() {
                    w.on_close();
                }
                glib::Propagation::Proceed
            }
        });
        self.keys();
    }

    fn icon_label(&self, icon: &str, text: &str) -> gtk::Box {
        let b = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        b.append(&gtk::Image::from_icon_name(icon));
        if !self.s().narrow {
            // fenêtre étroite : icônes seules
            b.append(&gtk::Label::new(Some(text)));
        }
        b
    }

    fn set_narrow(self: &Rc<Self>, on: bool) {
        if self.s().narrow == on {
            return;
        }
        self.m().narrow = on;
        self.b_share.set_child(Some(&self.icon_label("emblem-shared-symbolic", "Partager")));
        self.b_open.set_child(Some(&self.icon_label("adw-external-link-symbolic", "Original")));
        self.update_vbar();
        if self.compact_btn.is_active() {
            self.rebuild_rows();
            if !on && self.paned.position() < COMPACT_PANE {
                let p = self.paned.clone();
                glib::idle_add_local_once(move || p.set_position(COMPACT_PANE));
            }
        }
    }

    pub fn toast(&self, text: &str, timeout: u32) {
        let t = adw::Toast::builder().title(glib::markup_escape_text(text).as_str()).timeout(timeout).build();
        self.toasts.add_toast(t);
    }

    // ------------------------------------------------------------------ connexion
    pub fn reconnect(self: &Rc<Self>) {
        let c = self.cfg.borrow().clone();
        let pw = c.get_secret(Service::FreshRss);
        let client = (!c.url.is_empty() && !c.user.is_empty() && !pw.is_empty()).then(|| FreshRss::new(&c.url, &c.user, &pw, c.insecure));
        let key = c.get_secret(Service::Karakeep);
        let kk = (!c.karakeep_url.is_empty() && !key.is_empty())
            .then(|| Karakeep::new(&c.karakeep_url, &key, &c.karakeep_list, &c.karakeep_tags, c.karakeep_insecure));
        self.b_later.set_visible(kk.is_some());
        self.images.set_insecure(client.as_ref().map(|c| c.insecure));
        let connected = client.is_some();
        {
            let mut st = self.m();
            st.gen += 1;
            st.client = client;
            st.kk = kk;
            st.stream = c.stream.clone();
            st.items.clear();
            st.ids.clear();
            st.cont = None;
            st.sel = None;
            st.tree = None;
            st.last_unread = None;
            st.pending.clear();
        }
        self.clear_list();
        self.render_sidebar();
        self.render_view();
        if !connected {
            self.list.set_placeholder(Some(&self.welcome()));
            self.title.set_title("FeedRSS");
            self.title.set_subtitle("non connecté");
            if let Some(t) = self.m().timer.take() {
                t.remove();
            }
            return;
        }
        self.list.set_placeholder(Some(&status("Chargement…", "content-loading-symbolic")));
        self.refresh(false, false);
        self.schedule();
    }

    fn welcome(&self) -> adw::StatusPage {
        let s = adw::StatusPage::builder()
            .icon_name(APP_ID)
            .title("Bienvenue")
            .description("Connecte ton serveur FreshRSS pour lire tes flux.\nIl faut l'adresse, ton utilisateur et le mot de passe d'API (FreshRSS → Profil → Gestion de l'API).")
            .build();
        let b = gtk::Button::builder().label("Se connecter à FreshRSS").halign(gtk::Align::Center).build();
        b.add_css_class("pill");
        b.add_css_class("suggested-action");
        let app = self.app.clone();
        b.connect_clicked(move |_| app.activate_action("preferences", None));
        s.set_child(Some(&b));
        s
    }

    pub fn schedule(self: &Rc<Self>) {
        if let Some(t) = self.m().timer.take() {
            t.remove();
        }
        if self.s().client.is_none() {
            return;
        }
        let mins = self.cfg.borrow().refresh_minutes.max(2) as u32;
        let w = Rc::downgrade(self);
        let id = glib::timeout_add_seconds_local(mins * 60, move || {
            if let Some(w) = w.upgrade() {
                w.refresh(false, true);
            }
            glib::ControlFlow::Continue
        });
        self.m().timer = Some(id);
    }

    // ------------------------------------------------------------------ chargement
    /// Recharge l'arborescence et la première page ; les articles déjà affichés gardent leur état.
    pub fn refresh(self: &Rc<Self>, manual: bool, background: bool) {
        let Some(client) = self.s().client.clone() else { return };
        self.flush();
        let gen = self.s().gen;
        self.refresh_btn.set_sensitive(false);
        let unread_only = self.f_unread.is_active();
        let stream = self.s().stream.clone();
        let (page_size, oldest) = {
            let c = self.cfg.borrow();
            (c.page_size, c.oldest_first)
        };
        let work = move || -> crate::api::Result<(Tree, Page)> {
            let tree = client.tree()?;
            let page = client.stream(&stream, unread_only, page_size, oldest, None)?;
            Ok((tree, page))
        };
        let (w1, w2) = (self.clone(), self.clone());
        run(
            work,
            move |(tree, page)| {
                let w = w1;
                w.refresh_btn.set_sensitive(true);
                if gen != w.s().gen {
                    return;
                }
                let first = w.s().items.is_empty() && w.s().cont.is_none();
                w.notify_new(&tree, background);
                {
                    let mut st = w.m();
                    st.tree = Some(tree);
                    st.loaded_at = Some(page.loaded_at.clone());
                }
                if first {
                    w.m().cont = page.continuation.clone();
                    w.append(page.items);
                } else {
                    let fresh: Vec<Item> = {
                        let st = w.s();
                        page.items.into_iter().filter(|i| !st.ids.contains(&i.id)).collect()
                    };
                    let n = fresh.len() as i64;
                    if n > 0 {
                        w.prepend(fresh);
                    }
                    if manual {
                        w.toast(&if n == 0 { "Rien de nouveau".into() } else { plural(n, "nouvel article", "nouveaux articles") }, 3);
                    }
                }
                w.list.set_placeholder(Some(&w.empty_placeholder()));
                w.render_sidebar();
                w.update_title();
            },
            move |msg| {
                let w = w2;
                w.refresh_btn.set_sensitive(true);
                if gen != w.s().gen {
                    return;
                }
                if w.s().items.is_empty() {
                    let s = status("FreshRSS injoignable", "network-error-symbolic");
                    s.set_description(Some(&msg));
                    w.list.set_placeholder(Some(&s));
                }
                if !background {
                    w.toast(&msg, 6);
                }
            },
        );
    }

    fn notify_new(&self, tree: &Tree, background: bool) {
        let prev = self.m().last_unread.replace(tree.unread);
        let Some(prev) = prev else { return };
        if !(background && tree.unread > prev && self.cfg.borrow().notify && !self.window.is_active()) {
            return;
        }
        let note = gio::Notification::new(&plural(tree.unread - prev, "nouvel article", "nouveaux articles"));
        note.set_body(Some(&format!("{} non lus au total dans FreshRSS", tree.unread)));
        note.set_default_action("app.activate");
        self.app.send_notification(Some("nouveaux"), &note);
    }

    fn load_more(self: &Rc<Self>) {
        let (client, cont, gen, stream) = {
            let st = self.s();
            match (&st.client, &st.cont) {
                (Some(c), Some(cont)) if !st.loading => (c.clone(), cont.clone(), st.gen, st.stream.clone()),
                _ => return,
            }
        };
        self.m().loading = true;
        let unread_only = self.f_unread.is_active();
        let (page_size, oldest) = {
            let c = self.cfg.borrow();
            (c.page_size, c.oldest_first)
        };
        let (w1, w2) = (self.clone(), self.clone());
        run(
            move || client.stream(&stream, unread_only, page_size, oldest, Some(&cont)),
            move |page| {
                w1.m().loading = false;
                if gen != w1.s().gen {
                    return;
                }
                w1.m().cont = page.continuation;
                let fresh: Vec<Item> = {
                    let st = w1.s();
                    page.items.into_iter().filter(|i| !st.ids.contains(&i.id)).collect()
                };
                w1.append(fresh);
            },
            move |msg| {
                w2.m().loading = false;
                w2.toast(&msg, 5);
            },
        );
    }

    /// Change de flux ou de filtre : on repart d'une liste vide.
    fn switch(self: &Rc<Self>, stream: Option<String>) {
        if let Some(s) = stream {
            self.m().stream = s.clone();
            let mut c = self.cfg.borrow_mut();
            c.stream = s;
            c.save();
        }
        {
            let mut st = self.m();
            st.gen += 1;
            st.items.clear();
            st.ids.clear();
            st.cont = None;
            st.sel = None;
            st.loading = false;
        }
        self.clear_list();
        self.list.set_placeholder(Some(&status("Chargement…", "content-loading-symbolic")));
        self.render_view();
        self.update_title();
        self.render_sidebar();
        self.refresh(false, false);
        if self.split.is_collapsed() {
            self.split.set_show_sidebar(false);
        }
    }

    // ------------------------------------------------------------------ liste
    fn clear_list(&self) {
        self.list.remove_all();
        let mut st = self.m();
        st.rows.clear();
        st.row_ids.clear();
    }

    fn add_rows(self: &Rc<Self>, items: Vec<Item>, front: bool) {
        let order: Vec<Item> = if front { items.into_iter().rev().collect() } else { items };
        for it in order {
            {
                let mut st = self.m();
                st.ids.insert(it.id.clone());
                if front {
                    st.items.insert(0, it.clone());
                } else {
                    st.items.push(it.clone());
                }
            }
            let rr = self.row(&it);
            if front {
                self.list.prepend(&rr.row);
            } else {
                self.list.append(&rr.row);
            }
            let mut st = self.m();
            st.row_ids.insert(rr.row.clone(), it.id.clone());
            st.rows.insert(it.id.clone(), rr);
        }
        self.apply_search();
    }

    fn append(self: &Rc<Self>, items: Vec<Item>) {
        self.add_rows(items, false)
    }

    fn prepend(self: &Rc<Self>, items: Vec<Item>) {
        self.add_rows(items, true)
    }

    fn feed(&self, fid: &str) -> Option<Feed> {
        self.s().tree.as_ref()?.categories.iter().flat_map(|c| c.feeds.iter()).find(|f| f.id == fid).cloned()
    }

    fn row(self: &Rc<Self>, it: &Item) -> RowRef {
        let row = gtk::ListBoxRow::new();
        row.add_css_class("art");
        let compact = self.compact_btn.is_active();
        let narrow = self.s().narrow;
        let fav = favicon(&it.source, 16);
        if let Some(icon) = self.feed(&it.feed_id).map(|f| f.icon).filter(|i| !i.is_empty()) {
            let a = fav.clone();
            self.images.get(&icon, None, move |t| a.set_custom_image(Some(t)));
        }
        let date = if it.published != 0 { article::short_date(it.published) } else { String::new() };
        let star;
        let bx;
        if compact {
            bx = gtk::Box::builder().spacing(8).margin_start(8).margin_end(10).margin_top(6).margin_bottom(6).build();
            let dot = gtk::Box::builder().valign(gtk::Align::Center).build();
            dot.add_css_class("dot");
            let sb = gtk::Button::builder().label(if it.starred { "★" } else { "☆" }).valign(gtk::Align::Center).tooltip_text("Favori").build();
            for c in ["flat", "star", "circular"] {
                sb.add_css_class(c);
            }
            let id = it.id.clone();
            let w = Rc::downgrade(self);
            sb.connect_clicked(move |_| {
                if let Some(w) = w.upgrade() {
                    w.toggle_star(Some(&id))
                }
            });
            let src = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            src.append(&fav);
            if !narrow {
                // fenêtre étroite : le logo seul laisse la place au titre
                let l = label(&it.source, &["dim-label", "caption"]);
                l.set_ellipsize(pango::EllipsizeMode::End);
                l.set_max_width_chars(16);
                l.set_width_chars(16);
                src.append(&l);
            }
            let title = label(&it.title, &["t"]);
            title.set_ellipsize(pango::EllipsizeMode::End);
            title.set_hexpand(true);
            bx.append(&dot);
            bx.append(&sb);
            bx.append(&src);
            bx.append(&title);
            bx.append(&label(&date, &["dim-label", "caption", "numeric"]));
            let ex = if it.content.is_empty() { String::new() } else { format!("\n\n{}…", article::text_excerpt(&it.content, &it.title, 160)) };
            row.set_tooltip_text(Some(&format!("{}{ex}", it.title)));
            star = Star::Button(sb);
        } else {
            bx = gtk::Box::builder().spacing(12).margin_start(12).margin_end(12).margin_top(10).margin_bottom(10).build();
            let col = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(3).hexpand(true).build();
            let top = gtk::Box::new(gtk::Orientation::Horizontal, 7);
            top.append(&fav);
            let src = label(&it.source, &["dim-label", "caption"]);
            src.set_ellipsize(pango::EllipsizeMode::End);
            src.set_hexpand(true);
            top.append(&src);
            let sl = label("★", &["star", "on"]);
            sl.set_visible(it.starred);
            top.append(&sl);
            top.append(&label(&date, &["dim-label", "caption", "numeric"]));
            col.append(&top);
            let tline = gtk::Box::new(gtk::Orientation::Horizontal, 7);
            let dot = gtk::Box::builder().valign(gtk::Align::Start).margin_top(7).build();
            dot.add_css_class("dot");
            tline.append(&dot);
            let title = label(&it.title, &["t"]);
            title.set_wrap(true);
            title.set_wrap_mode(pango::WrapMode::WordChar);
            title.set_hexpand(true);
            title.set_lines(3);
            title.set_ellipsize(pango::EllipsizeMode::End);
            tline.append(&title);
            col.append(&tline);
            let ex = article::text_excerpt(&it.content, &it.title, 220);
            if !ex.is_empty() {
                let l = label(&ex, &["dim-label", "ex"]);
                l.set_wrap(true);
                l.set_wrap_mode(pango::WrapMode::WordChar);
                l.set_lines(2);
                l.set_ellipsize(pango::EllipsizeMode::End);
                col.append(&l);
            }
            bx.append(&col);
            if let Some(img) = it.image.as_ref().filter(|_| self.cfg.borrow().show_images) {
                // vignette recadrée à 2× sa taille d'affichage (86 × 64) pour rester nette
                let pic = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).can_shrink(true).build();
                pic.add_css_class("thumb");
                let frame = adw::Clamp::builder()
                    .maximum_size(86)
                    .tightening_threshold(86)
                    .child(&pic)
                    .valign(gtk::Align::Center)
                    .overflow(gtk::Overflow::Hidden)
                    .visible(false)
                    .build();
                frame.add_css_class("thumbbox");
                bx.append(&frame);
                self.images.get(img, Some((172, 128)), move |t| {
                    pic.set_paintable(Some(t));
                    frame.set_visible(true);
                });
            }
            star = Star::Label(sl);
        }
        row.set_child(Some(&bx));
        let rr = RowRef { row, star };
        Self::style(&rr, it);
        rr
    }

    fn style(rr: &RowRef, it: &Item) {
        if it.read {
            rr.row.add_css_class("read");
        } else {
            rr.row.remove_css_class("read");
        }
        match &rr.star {
            Star::Button(b) => {
                b.set_label(if it.starred { "★" } else { "☆" });
                if it.starred {
                    b.add_css_class("on")
                } else {
                    b.remove_css_class("on")
                }
            }
            Star::Label(l) => l.set_visible(it.starred),
        }
    }

    fn style_row(&self, id: &str) {
        let (rr, it) = {
            let st = self.s();
            (st.rows.get(id).cloned(), st.items.iter().find(|i| i.id == id).cloned())
        };
        if let (Some(rr), Some(it)) = (rr, it) {
            Self::style(&rr, &it);
        }
    }

    fn apply_search(&self) {
        let st = self.s();
        let q = st.query.trim().to_lowercase();
        for it in &st.items {
            if let Some(rr) = st.rows.get(&it.id) {
                let hay = format!("{} {} {}", it.title, it.source, article::text_excerpt(&it.content, "", 400)).to_lowercase();
                rr.row.set_visible(q.is_empty() || hay.contains(&q));
            }
        }
    }

    fn empty_placeholder(&self) -> adw::StatusPage {
        if !self.s().query.is_empty() {
            status("Aucun article chargé ne correspond", "edit-find-symbolic")
        } else if self.f_unread.is_active() {
            status("Tout est lu ici !", "object-select-symbolic")
        } else {
            status("Aucun article", "mail-read-symbolic")
        }
    }

    // ------------------------------------------------------------------ abonnements
    fn render_sidebar(self: &Rc<Self>) {
        let lst = &self.side_list;
        let y = self.side_sw.vadjustment().value();
        lst.remove_all();
        self.m().side_ids.clear();
        let (tree, stream) = {
            let st = self.s();
            (st.tree.clone(), st.stream.clone())
        };
        let collapsed = self.cfg.borrow().collapsed.clone();
        let only_unread = self.side_unread_btn.is_active();

        let add = |kind: &str, sid: &str, name: &str, count: i64, icon: Option<&str>, feed: Option<&Feed>, depth: i32| {
            let row = gtk::ListBoxRow::new();
            let b = gtk::Box::builder().spacing(8).margin_start(6 + depth * 18).margin_end(4).build();
            if kind == "cat" {
                let closed = collapsed.iter().any(|c| c == sid);
                let tw = gtk::Button::builder()
                    .icon_name(if closed { "pan-end-symbolic" } else { "pan-down-symbolic" })
                    .valign(gtk::Align::Center)
                    .tooltip_text(if closed { "Déplier" } else { "Replier" })
                    .build();
                for c in ["flat", "circular", "twisty"] {
                    tw.add_css_class(c);
                }
                let w = Rc::downgrade(self);
                let sid = sid.to_string();
                tw.connect_clicked(move |_| {
                    if let Some(w) = w.upgrade() {
                        w.toggle_cat(&sid)
                    }
                });
                b.append(&tw);
            }
            if let Some(f) = feed {
                let fav = favicon(name, 16);
                if !f.icon.is_empty() {
                    let a = fav.clone();
                    self.images.get(&f.icon, None, move |t| a.set_custom_image(Some(t)));
                }
                b.append(&fav);
            } else if let Some(i) = icon {
                b.append(&gtk::Image::from_icon_name(i));
            }
            let lab = label(name, &[]);
            lab.set_ellipsize(pango::EllipsizeMode::End);
            lab.set_hexpand(true);
            if kind == "cat" {
                lab.add_css_class("heading");
            }
            if feed.is_some() && count == 0 {
                lab.add_css_class("dim-label");
            }
            b.append(&lab);
            if count > 0 {
                b.append(&label(&if count < 1000 { count.to_string() } else { "999+".into() }, &["count", "numeric"]));
            }
            row.set_child(Some(&b));
            lst.append(&row);
            self.m().side_ids.insert(row.clone(), sid.to_string());
            if sid == stream {
                lst.select_row(Some(&row));
            }
        };

        add("all", "all", "Tous les articles", tree.as_ref().map(|t| t.unread).unwrap_or(0), Some("view-list-bullet-symbolic"), None, 0);
        add("starred", "starred", "Favoris", 0, Some("starred-symbolic"), None, 0);
        if let Some(t) = &tree {
            let sep = gtk::ListBoxRow::builder().selectable(false).activatable(false).build();
            let l = label("CATÉGORIES", &["caption-heading", "dim-label"]);
            l.set_margin_top(14);
            l.set_margin_start(10);
            l.set_margin_bottom(2);
            sep.set_child(Some(&l));
            lst.append(&sep);
            for c in &t.categories {
                let feeds: Vec<&Feed> = c.feeds.iter().filter(|f| f.unread > 0 || !only_unread || f.id == stream).collect();
                if only_unread && c.unread == 0 && c.id != stream && feeds.is_empty() {
                    continue;
                }
                add("cat", &c.id, &c.name, c.unread, None, None, 0);
                if !collapsed.contains(&c.id) {
                    for f in feeds {
                        add("feed", &f.id, &f.name, f.unread, None, Some(f), 1);
                    }
                }
            }
        }
        let adj = self.side_sw.vadjustment();
        glib::idle_add_local_once(move || adj.set_value(y));
    }

    fn toggle_cat(self: &Rc<Self>, cid: &str) {
        {
            let mut c = self.cfg.borrow_mut();
            if let Some(p) = c.collapsed.iter().position(|x| x == cid) {
                c.collapsed.remove(p);
            } else {
                c.collapsed.push(cid.to_string());
            }
            c.save();
        }
        self.render_sidebar();
    }

    fn on_side_row(self: &Rc<Self>, row: &gtk::ListBoxRow) {
        let (sid, cur) = {
            let st = self.s();
            (st.side_ids.get(row).cloned(), st.stream.clone())
        };
        match sid {
            Some(s) if s != cur => self.switch(Some(s)),
            _ => {
                if self.split.is_collapsed() {
                    self.split.set_show_sidebar(false);
                }
            }
        }
    }

    fn stream_name(&self) -> String {
        let st = self.s();
        match st.stream.as_str() {
            "all" => return "Tous les articles".into(),
            "starred" => return "Favoris".into(),
            _ => {}
        }
        for c in st.tree.iter().flat_map(|t| t.categories.iter()) {
            if c.id == st.stream {
                return c.name.clone();
            }
            if let Some(f) = c.feeds.iter().find(|f| f.id == st.stream) {
                return f.name.clone();
            }
        }
        "Flux".into()
    }

    fn stream_unread(&self) -> Option<i64> {
        let st = self.s();
        let t = st.tree.as_ref()?;
        match st.stream.as_str() {
            "all" => return Some(t.unread),
            "starred" => return None,
            _ => {}
        }
        for c in &t.categories {
            if c.id == st.stream {
                return Some(c.unread);
            }
            if let Some(f) = c.feeds.iter().find(|f| f.id == st.stream) {
                return Some(f.unread);
            }
        }
        None
    }

    fn update_title(&self) {
        self.title.set_title(&self.stream_name());
        let sub = match self.stream_unread() {
            None => String::new(),
            Some(0) => "tout est lu".into(),
            Some(n) => format!("{n} non lu{}", if n > 1 { "s" } else { "" }),
        };
        self.title.set_subtitle(&sub);
        let total = self.s().tree.as_ref().map(|t| t.unread).unwrap_or(0);
        self.window.set_title(Some(&if total > 0 { format!("FeedRSS ({total})") } else { "FeedRSS".into() }));
        self.readall_btn.set_sensitive(self.s().stream != "starred");
    }

    // ------------------------------------------------------------------ lecture
    fn current(&self) -> Option<Item> {
        let st = self.s();
        let sel = st.sel.as_ref()?;
        st.items.iter().find(|i| &i.id == sel).cloned()
    }

    fn open_item(self: &Rc<Self>, id: &str, scroll: bool) {
        let Some(it) = self.s().items.iter().find(|i| i.id == id).cloned() else { return };
        self.m().sel = Some(it.id.clone());
        let row = self.s().rows.get(id).map(|r| r.row.clone());
        if let Some(row) = row {
            self.list.select_row(Some(&row));
            if scroll {
                row.grab_focus();
            }
        }
        if self.cfg.borrow().mark_on_open {
            self.set_read(std::slice::from_ref(&it.id), true);
        }
        self.render_view();
    }

    pub fn render_view(&self) {
        let dark = adw::StyleManager::default().is_dark();
        let html = match self.current() {
            None => article::empty_html(dark, self.s().client.is_some()),
            Some(it) => {
                let icon = self.feed(&it.feed_id).map(|f| f.icon).filter(|i| !i.is_empty());
                article::article_html(&it, dark, self.cfg.borrow().font_scale, icon.as_deref())
            }
        };
        self.web.load_html(&html, None);
        self.update_vbar();
    }

    fn update_vbar(&self) {
        let it = self.current();
        for b in [&self.b_star, &self.b_read, &self.b_later, &self.b_share, &self.b_open] {
            b.set_sensitive(it.is_some());
        }
        let (starred, read, saved) = it.as_ref().map(|i| (i.starred, i.read, i.saved.is_some())).unwrap_or_default();
        self.b_star.set_child(Some(&self.icon_label(
            if starred { "starred-symbolic" } else { "non-starred-symbolic" },
            if starred { "En favori" } else { "Favori" },
        )));
        self.b_read.set_child(Some(&self.icon_label(
            if read { "mail-unread-symbolic" } else { "mail-read-symbolic" },
            if read { "Marquer non lu" } else { "Marquer lu" },
        )));
        self.b_later.set_child(Some(&self.icon_label(
            if saved { "object-select-symbolic" } else { "bookmark-new-symbolic" },
            if saved { "Dans Karakeep" } else { "Lire plus tard" },
        )));
        self.b_share.set_child(Some(&self.icon_label("emblem-shared-symbolic", "Partager")));
        self.b_open.set_child(Some(&self.icon_label("adw-external-link-symbolic", "Original")));
    }

    pub fn launch(&self, uri: &str) {
        let low = uri.to_lowercase();
        if low.starts_with("http://") || low.starts_with("https://") {
            gtk::UriLauncher::new(uri).launch(Some(&self.window), gio::Cancellable::NONE, |_| {});
        }
    }

    fn open_original(&self) {
        if let Some(it) = self.current().filter(|i| !i.link.is_empty()) {
            self.launch(&it.link);
        }
    }

    fn step(self: &Rc<Self>, d: i32) {
        let (vis, sel) = {
            let st = self.s();
            let vis: Vec<String> = st.items.iter().filter(|i| st.rows.get(&i.id).is_some_and(|r| r.row.is_visible())).map(|i| i.id.clone()).collect();
            (vis, st.sel.clone())
        };
        if vis.is_empty() {
            return;
        }
        let idx = sel.and_then(|s| vis.iter().position(|i| *i == s));
        let n = match idx {
            None => 0,
            Some(i) => (i as i64 + d as i64).clamp(0, vis.len() as i64 - 1) as usize,
        };
        self.open_item(&vis[n], true);
        if d > 0 && n + 5 > vis.len() {
            self.load_more();
        }
    }

    // ------------------------------------------------------------------ actions
    fn bump(st: &mut State, feed_id: &str, delta: i64) {
        let Some(t) = st.tree.as_mut() else { return };
        for c in &mut t.categories {
            if let Some(f) = c.feeds.iter_mut().find(|f| f.id == feed_id) {
                f.unread = (f.unread + delta).max(0);
                c.unread = (c.unread + delta).max(0);
                break;
            }
        }
        t.unread = (t.unread + delta).max(0);
    }

    fn set_read(self: &Rc<Self>, ids: &[String], read: bool) {
        if self.s().client.is_none() {
            return;
        }
        let changed: Vec<String> = {
            let mut st = self.m();
            let mut changed = vec![];
            for i in 0..st.items.len() {
                if ids.contains(&st.items[i].id) && st.items[i].read != read {
                    st.items[i].read = read;
                    let (id, fid) = (st.items[i].id.clone(), st.items[i].feed_id.clone());
                    Self::bump(&mut st, &fid, if read { -1 } else { 1 });
                    st.pending.insert(id.clone(), read);
                    changed.push(id);
                }
            }
            changed
        };
        for id in &changed {
            self.style_row(id);
        }
        if !changed.is_empty() {
            self.render_sidebar();
            self.update_title();
            if let Some(s) = self.m().flush_src.take() {
                s.remove();
            }
            let w = Rc::downgrade(self);
            let src = glib::timeout_add_local_once(std::time::Duration::from_millis(800), move || {
                if let Some(w) = w.upgrade() {
                    w.m().flush_src = None;
                    w.flush();
                }
            });
            self.m().flush_src = Some(src);
        }
    }

    fn flush(self: &Rc<Self>) {
        if let Some(s) = self.m().flush_src.take() {
            s.remove();
        }
        let (p, client) = {
            let mut st = self.m();
            if st.pending.is_empty() || st.client.is_none() {
                return;
            }
            (std::mem::take(&mut st.pending), st.client.clone().unwrap())
        };
        let r: Vec<String> = p.iter().filter(|(_, v)| **v).map(|(k, _)| k.clone()).collect();
        let u: Vec<String> = p.iter().filter(|(_, v)| !**v).map(|(k, _)| k.clone()).collect();
        let w = self.clone();
        run(
            move || {
                for chunk in r.chunks(200) {
                    client.mark(chunk, Some(true), None)?;
                }
                for chunk in u.chunks(200) {
                    client.mark(chunk, Some(false), None)?;
                }
                Ok(())
            },
            |_| {},
            move |m| w.toast(&format!("FreshRSS : {m}"), 5),
        );
    }

    /// Envoi immédiat et bloquant (fermeture de la fenêtre).
    pub(super) fn flush_now(&self) {
        let (p, client) = {
            let mut st = self.m();
            if let Some(s) = st.flush_src.take() {
                s.remove();
            }
            match st.client.clone() {
                Some(c) if !st.pending.is_empty() => (std::mem::take(&mut st.pending), c),
                _ => return,
            }
        };
        let r: Vec<String> = p.iter().filter(|(_, v)| **v).map(|(k, _)| k.clone()).collect();
        let u: Vec<String> = p.iter().filter(|(_, v)| !**v).map(|(k, _)| k.clone()).collect();
        let _ = client.mark(&r, Some(true), None);
        let _ = client.mark(&u, Some(false), None);
    }

    fn target(&self, id: Option<&str>) -> Option<Item> {
        match id {
            Some(id) => self.s().items.iter().find(|i| i.id == id).cloned(),
            None => self.current(),
        }
    }

    fn toggle_read(self: &Rc<Self>, id: Option<&str>) {
        if let Some(it) = self.target(id) {
            self.set_read(std::slice::from_ref(&it.id), !it.read);
            self.update_vbar();
        }
    }

    fn set_starred(&self, id: &str, on: bool) {
        if let Some(it) = self.m().items.iter_mut().find(|i| i.id == id) {
            it.starred = on;
        }
        self.style_row(id);
        if self.s().sel.as_deref() == Some(id) {
            self.update_vbar();
        }
    }

    fn toggle_star(self: &Rc<Self>, id: Option<&str>) {
        let Some(it) = self.target(id) else { return };
        let Some(client) = self.s().client.clone() else { return };
        let star = !it.starred;
        self.set_starred(&it.id, star);
        self.toast(if star { "Ajouté aux favoris ★" } else { "Retiré des favoris" }, 2);
        let w = self.clone();
        let id = it.id.clone();
        run(
            move || client.mark(&[id], None, Some(star)),
            |_| {},
            move |m| {
                w.set_starred(&it.id, !star);
                w.toast(&format!("FreshRSS : {m}"), 5);
            },
        );
    }

    fn on_read_all(self: &Rc<Self>) {
        let Some(client) = self.s().client.clone() else { return };
        if self.s().stream == "starred" {
            return;
        }
        let name = self.stream_name();
        let d = adw::AlertDialog::new(Some("Tout marquer comme lu ?"), Some(&format!("Tous les articles de « {name} » seront marqués comme lus dans FreshRSS.")));
        d.add_response("cancel", "Annuler");
        d.add_response("ok", "Tout marquer comme lu");
        d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
        d.set_default_response(Some("ok"));
        d.set_close_response("cancel");
        let w = self.clone();
        d.connect_response(None, move |_, r| {
            if r != "ok" {
                return;
            }
            let (stream, ts) = {
                let st = w.s();
                (st.stream.clone(), st.loaded_at.clone())
            };
            let client = client.clone();
            let (w1, w2, name) = (w.clone(), w.clone(), name.clone());
            run(
                move || client.mark_all_read(&stream, ts.as_deref()),
                move |_| {
                    w1.toast(&format!("« {name} » : tout est lu ✓"), 3);
                    let ids: Vec<String> = {
                        let mut st = w1.m();
                        st.items.iter_mut().for_each(|i| i.read = true);
                        st.items.iter().map(|i| i.id.clone()).collect()
                    };
                    for id in ids {
                        w1.style_row(&id);
                    }
                    w1.update_vbar();
                    w1.refresh(false, false);
                },
                move |m| w2.toast(&format!("FreshRSS : {m}"), 5),
            );
        });
        d.present(Some(&self.window));
    }

    fn read_later(self: &Rc<Self>) {
        let Some(it) = self.current() else { return };
        let Some(kk) = self.s().kk.clone() else { return };
        if let Some(link) = &it.saved {
            self.launch(link);
            return;
        }
        let low = it.link.to_lowercase();
        if !(low.starts_with("http://") || low.starts_with("https://")) {
            self.toast("Cet article n'a pas de lien à enregistrer", 3);
            return;
        }
        self.b_later.set_sensitive(false);
        let (w1, w2) = (self.clone(), self.clone());
        let (link, title, id) = (it.link.clone(), it.title.clone(), it.id.clone());
        run(
            move || kk.save(&link, &title),
            move |(existed, link, warn)| {
                let w = w1;
                if let Some(i) = w.m().items.iter_mut().find(|i| i.id == id) {
                    i.saved = Some(link);
                }
                w.b_later.set_sensitive(true);
                let msg = if existed { "Déjà dans Karakeep" } else { "Ajouté à Karakeep ✓" };
                w.toast(&if warn.is_empty() { msg.to_string() } else { format!("{msg} ({warn})") }, 4);
                if w.cfg.borrow().karakeep_read {
                    w.set_read(&[id], true);
                }
                w.update_vbar();
            },
            move |m| {
                w2.b_later.set_sensitive(true);
                w2.toast(&format!("Karakeep : {m}"), 6);
            },
        );
    }

    fn share(self: &Rc<Self>) {
        if let Some(it) = self.current() {
            super::share_dialog::present(self, &it);
        }
    }

    // ------------------------------------------------------------------ réglages d'affichage
    pub fn on_compact(self: &Rc<Self>) {
        let on = self.compact_btn.is_active();
        {
            let mut c = self.cfg.borrow_mut();
            c.compact = on;
            c.save();
        }
        // en compact, la colonne de liste s'élargit pour laisser de la place aux titres
        let pos = self.paned.position();
        if on && pos < COMPACT_PANE {
            self.m().pane_before = Some(pos);
            self.paned.set_position(COMPACT_PANE);
        } else if !on {
            if let Some(p) = self.m().pane_before.take() {
                self.paned.set_position(p);
            }
        }
        if let Some(a) = self.window.lookup_action("compact") {
            a.change_state(&on.to_variant());
        }
        self.rebuild_rows();
    }

    fn rebuild_rows(self: &Rc<Self>) {
        let sel = self.s().sel.clone();
        let items = {
            let mut st = self.m();
            st.ids.clear();
            std::mem::take(&mut st.items)
        };
        self.clear_list();
        self.append(items);
        let row = sel.and_then(|s| self.s().rows.get(&s).map(|r| r.row.clone()));
        if let Some(row) = row {
            self.list.select_row(Some(&row));
            glib::idle_add_local_once(move || {
                row.grab_focus();
            });
        }
    }

    fn on_filter(self: &Rc<Self>) {
        {
            let mut c = self.cfg.borrow_mut();
            c.unread_only = self.f_unread.is_active();
            c.save();
        }
        self.switch(None);
    }

    fn on_search(&self) {
        self.m().query = self.search.text().to_string();
        self.apply_search();
        self.list.set_placeholder(Some(&self.empty_placeholder()));
    }

    // ------------------------------------------------------------------ clavier
    fn keys(self: &Rc<Self>) {
        let k = gtk::EventControllerKey::new();
        k.set_propagation_phase(gtk::PropagationPhase::Capture);
        let w = Rc::downgrade(self);
        k.connect_key_pressed(move |_, keyval, _, state| match w.upgrade() {
            Some(w) => w.on_key(keyval, state),
            None => glib::Propagation::Proceed,
        });
        self.window.add_controller(k);

        let action = |name: &str, f: Box<dyn Fn(&Rc<Win>)>| {
            let a = gio::SimpleAction::new(name, None);
            let w = Rc::downgrade(self);
            a.connect_activate(move |_, _| {
                if let Some(w) = w.upgrade() {
                    f(&w)
                }
            });
            self.window.add_action(&a);
        };
        action("find", Box::new(|w| w.search_btn.set_active(!w.search_btn.is_active())));
        action("toggle-sidebar", Box::new(|w| w.side_btn.set_active(!w.side_btn.is_active())));
        action("read-all", Box::new(|w| w.on_read_all()));
        action("refresh", Box::new(|w| w.refresh(true, false)));
        let a = gio::SimpleAction::new_stateful("compact", None, &self.cfg.borrow().compact.to_variant());
        let w = Rc::downgrade(self);
        a.connect_activate(move |_, _| {
            if let Some(w) = w.upgrade() {
                w.compact_btn.set_active(!w.compact_btn.is_active())
            }
        });
        self.window.add_action(&a);
    }

    fn on_key(self: &Rc<Self>, keyval: gdk::Key, state: gdk::ModifierType) -> glib::Propagation {
        if state.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK | gdk::ModifierType::SUPER_MASK) {
            return glib::Propagation::Proceed;
        }
        // une fenêtre (préférences, partage, confirmation) est ouverte par-dessus : les lettres lui reviennent
        if self.window.visible_dialog().is_some() {
            return glib::Propagation::Proceed;
        }
        if let Some(f) = gtk::prelude::GtkWindowExt::focus(&self.window) {
            if f.is::<gtk::Text>() || f.is::<gtk::Entry>() || f.is::<gtk::TextView>() || f.is::<gtk::SearchEntry>() || f.ancestor(gtk::SearchEntry::static_type()).is_some() {
                return glib::Propagation::Proceed;
            }
        }
        let Some(name) = keyval.name() else { return glib::Propagation::Proceed };
        match name.as_str() {
            "j" => self.step(1),
            "k" => self.step(-1),
            "s" => self.toggle_star(None),
            "m" => self.toggle_read(None),
            "o" | "v" => self.open_original(),
            "r" => self.refresh(true, false),
            "l" => self.read_later(),
            "p" => self.share(),
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    }

    // ------------------------------------------------------------------ fermeture
    fn on_close(&self) {
        self.flush_now();
        let (w, h) = self.window.default_size();
        let mut c = self.cfg.borrow_mut();
        c.width = w;
        c.height = h;
        c.maximized = self.window.is_maximized();
        c.pane = self.paned.position();
        c.save();
    }
}
