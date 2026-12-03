//! Favicons et vignettes : cache disque (14 jours) + mémoire, téléchargés en arrière-plan.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, SystemTime};

use gtk::gdk_pixbuf::{InterpType, Pixbuf, PixbufLoader};
use gtk::prelude::*;
use gtk::{gdk, glib};

use crate::api;
use crate::config::cache_dir;

const MAX_AGE: Duration = Duration::from_secs(14 * 86400);
const MAX_BYTES: usize = 2_000_000;

type Callback = Box<dyn Fn(&gdk::Texture)>;

pub struct ImageCache {
    dir: PathBuf,
    mem: RefCell<HashMap<String, Option<gdk::Texture>>>,
    waiting: RefCell<HashMap<String, Vec<Callback>>>,
    /// None : pas de serveur configuré, on ne télécharge rien.
    insecure: Cell<Option<bool>>,
}

impl ImageCache {
    pub fn new() -> Rc<Self> {
        let dir = cache_dir().join("images");
        let _ = std::fs::create_dir_all(&dir);
        // ménage en arrière-plan : les fichiers de plus de 14 jours sont supprimés
        let d = dir.clone();
        std::thread::spawn(move || {
            for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                let old = e.metadata().and_then(|m| m.modified()).map(|t| t.elapsed().unwrap_or_default() > MAX_AGE).unwrap_or(false);
                if old {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        });
        Rc::new(ImageCache { dir, mem: Default::default(), waiting: Default::default(), insecure: Cell::new(None) })
    }

    pub fn set_insecure(&self, v: Option<bool>) {
        self.insecure.set(v);
    }

    /// Appelle `cb(texture)` dès que l'image est prête ; `crop=(l, h)` la recadre au centre à cette taille.
    pub fn get(self: &Rc<Self>, url: &str, crop: Option<(i32, i32)>, cb: impl Fn(&gdk::Texture) + 'static) {
        if url.is_empty() {
            return;
        }
        let key = match crop {
            Some((w, h)) => format!("{url}|{w}x{h}"),
            None => url.to_string(),
        };
        if let Some(t) = self.mem.borrow().get(&key) {
            if let Some(t) = t {
                cb(t);
            }
            return;
        }
        {
            let mut w = self.waiting.borrow_mut();
            if let Some(v) = w.get_mut(&key) {
                v.push(Box::new(cb));
                return;
            }
            w.insert(key.clone(), vec![Box::new(cb)]);
        }
        let path = self.dir.join(sha1_smol::Sha1::from(url).digest().to_string());
        let insecure = self.insecure.get();
        let url = url.to_string();
        let me = self.clone();
        let load = move || -> Result<Option<Vec<u8>>, api::ApiError> {
            let fresh = std::fs::metadata(&path).and_then(|m| m.modified()).map(|t| SystemTime::now().duration_since(t).unwrap_or_default() < MAX_AGE);
            if fresh.unwrap_or(false) {
                return Ok(std::fs::read(&path).ok());
            }
            let Some(ins) = insecure else { return Ok(None) };
            let data = api::fetch_bytes(&url, ins, MAX_BYTES);
            if let Some(d) = &data {
                let _ = std::fs::write(&path, d);
            }
            Ok(data)
        };
        let k2 = key.clone();
        let me2 = me.clone();
        super::run(load, move |data| me.ready(&key, data.as_deref(), crop), move |_| me2.ready(&k2, None, crop));
    }

    fn ready(&self, key: &str, data: Option<&[u8]>, crop: Option<(i32, i32)>) {
        let tex = data.and_then(|d| match crop {
            Some((w, h)) => Self::crop(d, w, h).map(|pb| {
                #[allow(deprecated)]
                gdk::Texture::for_pixbuf(&pb)
            }),
            None => gdk::Texture::from_bytes(&glib::Bytes::from(d)).ok().or_else(|| {
                #[allow(deprecated)]
                Self::pixbuf(d).map(|pb| gdk::Texture::for_pixbuf(&pb))
            }),
        });
        self.mem.borrow_mut().insert(key.to_string(), tex.clone());
        let cbs = self.waiting.borrow_mut().remove(key).unwrap_or_default();
        if let Some(t) = tex {
            for f in cbs {
                f(&t);
            }
        }
    }

    fn pixbuf(data: &[u8]) -> Option<Pixbuf> {
        let loader = PixbufLoader::new();
        loader.write(data).ok()?;
        loader.close().ok()?;
        loader.pixbuf()
    }

    fn crop(data: &[u8], w: i32, h: i32) -> Option<Pixbuf> {
        let pb = Self::pixbuf(data)?;
        let (sw, sh) = (pb.width() as f64, pb.height() as f64);
        if sw < 1.0 || sh < 1.0 {
            return None;
        }
        let scale = (w as f64 / sw).max(h as f64 / sh);
        let (tw, th) = (w.max((sw * scale).round() as i32), h.max((sh * scale).round() as i32));
        let pb = pb.scale_simple(tw, th, InterpType::Bilinear)?;
        Some(pb.new_subpixbuf((tw - w) / 2, (th - h) / 2, w, h))
    }
}
