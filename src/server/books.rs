//! Livre et plume : le jeu envoie chaque page écrite (BookEdit), le serveur la range dans le
//! livre ; signé, il devient un livre écrit au nom du joueur. Les pages voyagent avec l'objet
//! (voir `item::label::Book`).

use super::*;
use crate::item::label::{self, Book};

/// BookEdit (BedrockProtocol) : case de l'inventaire, action, puis selon l'action.
pub(super) const ID_BOOK_EDIT: u32 = 97;

/// Modifications de livre acceptées par joueur sur une fenêtre de 5 secondes (100 ticks).
const BOOK_WINDOW: u64 = 100;
const BOOK_EDITS_PER_WINDOW: u32 = 40;

#[derive(Debug, PartialEq)]
pub(super) enum BookEdit {
    Replace(usize, String),
    Add(usize, String),
    Delete(usize),
    Swap(usize, usize),
    Sign(String),
}

/// Lit un BookEdit : (case, modification).
pub(super) fn read_book_edit(body: &[u8]) -> Option<(usize, BookEdit)> {
    let mut p = 0;
    let slot = bedrock::read_vari32(body, &mut p)?;
    let kind = bedrock::read_varu32(body, &mut p)?;
    let page = |p: &mut usize| {
        bedrock::read_vari32(body, p)
            .filter(|n| (0..label::PAGES_MAX as i32).contains(n))
            .map(|n| n as usize)
    };
    let edit = match kind {
        0 | 1 => {
            let n = page(&mut p)?;
            let text = bedrock::read_string(body, &mut p, 4096)?.to_string();
            if kind == 0 {
                BookEdit::Replace(n, text)
            } else {
                BookEdit::Add(n, text)
            }
        }
        2 => BookEdit::Delete(page(&mut p)?),
        3 => {
            let a = page(&mut p)?;
            BookEdit::Swap(a, page(&mut p)?)
        }
        4 => BookEdit::Sign(bedrock::read_string(body, &mut p, 1024)?.to_string()),
        _ => return None,
    };
    Some(((0..36).contains(&slot).then_some(slot as usize)?, edit))
}

/// Applique une modification au livre (les pages manquantes avant celle écrite sont créées
/// vides, comme le fait le jeu).
pub(super) fn edit_book(b: &mut Book, edit: &BookEdit) {
    let grow = |b: &mut Book, n: usize| {
        while b.pages.len() < n.min(label::PAGES_MAX) {
            b.pages.push(String::new());
        }
    };
    match edit {
        BookEdit::Replace(n, text) => {
            grow(b, n + 1);
            if let Some(p) = b.pages.get_mut(*n) {
                *p = text.clone();
            }
        }
        BookEdit::Add(n, text) => {
            grow(b, *n);
            if b.pages.len() < label::PAGES_MAX {
                b.pages.insert((*n).min(b.pages.len()), text.clone());
            }
        }
        BookEdit::Delete(n) => {
            if *n < b.pages.len() {
                b.pages.remove(*n);
            }
        }
        BookEdit::Swap(a, c) => {
            if *a < b.pages.len() && *c < b.pages.len() {
                b.pages.swap(*a, *c);
            }
        }
        BookEdit::Sign(title) => {
            b.signed = true;
            b.title = title.chars().take(label::TITLE_MAX).collect();
        }
    }
}

impl Server {
    /// Le joueur écrit dans le livre et plume de cette case.
    pub(super) fn on_book_edit(&mut self, addr: &SocketAddr, body: &[u8]) {
        let Some((slot, edit)) = read_book_edit(body) else {
            return;
        };
        let Some(d) = self.data.clone() else { return };
        let Some(written) = self.item_id("written_book") else {
            return;
        };
        let tick = self.tick;
        let Some(c) = self.clients.get_mut(addr) else {
            return;
        };
        // Le jeu envoie une modification par page tournée ou changée : un flot ininterrompu
        // ne vient pas d'un joueur qui écrit
        if tick.saturating_sub(c.book_window) >= BOOK_WINDOW {
            c.book_window = tick;
            c.book_count = 0;
        }
        c.book_count += 1;
        if c.book_count > BOOK_EDITS_PER_WINDOW {
            if c.book_count == BOOK_EDITS_PER_WINDOW + 1 {
                // (le jeu a déjà affiché sa modification : il retrouve le livre du serveur)
                self.send_inventory(addr);
            }
            return;
        }
        let Some(stack) = c.inv.main.slots.get(slot).copied() else {
            return;
        };
        if d.item_by_id(stack.id).map(|i| i.name.as_str()) != Some("minecraft:writable_book") {
            return;
        }
        let mut book = label::book(stack.label).unwrap_or_default();
        edit_book(&mut book, &edit);
        let signing = matches!(edit, BookEdit::Sign(_));
        if signing {
            book.author = c.name.clone().unwrap_or_default();
        }
        let mut next = stack;
        next.label = label::with_book(stack.label, &book);
        if signing {
            next.id = written;
        }
        c.inv.main.slots[slot] = next;
        c.inv_touched = true;
        // (signé, l'objet change : le jeu le reçoit ; les pages, il les a déjà)
        if signing {
            self.send_inventory(addr);
            self.show_held(addr);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn book_edits_are_read_and_applied() {
        // Case 2, page 1 remplacée par « salut »
        let mut body = vec![4, 0, 2, 5];
        body.extend_from_slice(b"salut");
        body.push(0);
        let (slot, edit) = read_book_edit(&body).unwrap();
        assert_eq!((slot, &edit), (2, &BookEdit::Replace(1, "salut".into())));
        let mut b = Book::default();
        edit_book(&mut b, &edit);
        assert_eq!(b.pages, vec!["".to_string(), "salut".to_string()]);
        edit_book(&mut b, &BookEdit::Add(0, "début".into()));
        edit_book(&mut b, &BookEdit::Swap(0, 2));
        assert_eq!(
            b.pages,
            vec!["salut".to_string(), "".to_string(), "début".to_string()]
        );
        edit_book(&mut b, &BookEdit::Delete(1));
        edit_book(&mut b, &BookEdit::Sign("Mon livre".into()));
        assert!(b.signed && b.title == "Mon livre" && b.pages.len() == 2);
        // Page hors du livre, case hors de l'inventaire : refusés
        assert!(read_book_edit(&[0, 2, 200, 1]).is_none());
        assert!(read_book_edit(&[200, 1, 2, 0]).is_none());
    }
}
