//! Les formulaires des plugins (`server.form`, `server.modal`, `server.customForm`) : les
//! fenêtres du jeu à boutons, à deux choix ou à champs. Le plugin décrit le formulaire en
//! JSON (format du jeu), le serveur l'envoie (ModalFormRequest) et rapporte la réponse
//! (ModalFormResponse) au plugin qui l'a ouvert.
//!
//! Un pack de ressources peut changer leur apparence (JSON UI) : voir docs/FORMULAIRES.md.

use super::*;

/// ModalFormRequest : numéro du formulaire, puis sa description en JSON.
pub const ID_FORM_REQUEST: u32 = 100;
/// ModalFormResponse : numéro, réponse facultative (JSON), raison de fermeture facultative.
pub const ID_FORM_RESPONSE: u32 = 101;

/// Taille maximale d'un formulaire envoyé, et d'une réponse lue.
const MAX_FORM: usize = 256 * 1024;
const MAX_RESPONSE: usize = 64 * 1024;
/// Formulaires en attente de réponse, par joueur.
const MAX_PENDING: usize = 16;

/// Un formulaire ouvert chez un joueur : son identifiant côté plugin (« plugin#numéro »).
pub(super) struct Pending {
    pub id: u32,
    pub form: String,
}

/// Lit une réponse : (numéro, réponse JSON ou rien si fermé).
pub(super) fn parse_response(body: &[u8]) -> Option<(u32, Option<String>)> {
    let mut pos = 0;
    let id = bedrock::read_varu32(body, &mut pos)?;
    let has = *body.get(pos)? != 0;
    pos += 1;
    if !has {
        return Some((id, None));
    }
    let len = bedrock::read_varu32(body, &mut pos)? as usize;
    if len > MAX_RESPONSE || pos + len > body.len() {
        return None;
    }
    let text = String::from_utf8_lossy(&body[pos..pos + len]).into_owned();
    Some((id, Some(text)))
}

/// Corps d'un ModalFormRequest.
pub fn request(id: u32, json: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(json.len() + 8);
    bedrock::write_varu32(&mut out, id);
    bedrock::write_string(&mut out, json);
    out
}

impl Server {
    /// Demande d'un plugin : `send`, avec « pseudo<TAB>description JSON ».
    pub(super) fn form_action(&mut self, plugin: &str, form: &str, op: &str, sheet: &str) {
        if op != "send" {
            return;
        }
        let Some((player, json)) = sheet.split_once('\t') else {
            return;
        };
        if json.len() > MAX_FORM || crate::json::parse(json).is_err() {
            return warn!(
                "[{}] formulaire « {} » refusé : description invalide ou trop longue",
                plugin,
                crate::log::clean(form, 32)
            );
        }
        let Some(addr) = self.addr_of(player) else {
            return;
        };
        self.form_seq = self.form_seq.wrapping_add(1).max(1);
        let id = self.form_seq;
        let list = self.forms.entry(addr).or_default();
        if list.len() >= MAX_PENDING {
            list.remove(0);
        }
        list.push(Pending {
            id,
            form: form.to_string(),
        });
        self.send(&addr, ID_FORM_REQUEST, &request(id, json));
    }

    /// Réponse d'un joueur à un formulaire.
    pub(super) fn on_form_response(&mut self, addr: &SocketAddr, body: &[u8]) {
        let Some((id, data)) = parse_response(body) else {
            return;
        };
        // (le jeu envoie parfois une seconde réponse vide après un clic : le formulaire est
        // déjà rangé, elle est ignorée)
        let Some(list) = self.forms.get_mut(addr) else {
            return;
        };
        let Some(i) = list.iter().position(|p| p.id == id) else {
            return;
        };
        let pending = list.remove(i);
        let Some(name) = self.clients.get(addr).and_then(|c| c.name.clone()) else {
            return;
        };
        let value = match data.as_deref().map(str::trim) {
            None | Some("null") => LVal::Nil,
            Some(text) => match crate::json::parse(text) {
                Ok(v) => LVal::from_json(&v),
                Err(_) => LVal::Nil,
            },
        };
        self.emit(
            "form_response",
            &[LVal::Player(name), LVal::Str(pending.form), value],
        );
    }

    /// Joueur parti : ses formulaires en attente sont oubliés.
    pub(super) fn forget_forms(&mut self, addr: &SocketAddr) {
        self.forms.remove(addr);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Formats relevés dans BedrockProtocol (PocketMine) : numéro en varint, réponse et raison
    /// de fermeture facultatives (un booléen puis la valeur).
    #[test]
    fn requests_and_responses_follow_the_game_format() {
        assert_eq!(request(3, "{}"), vec![3, 2, b'{', b'}']);
        assert_eq!(
            parse_response(&[7, 1, 1, b'2', 0]),
            Some((7, Some("2".to_string())))
        );
        assert_eq!(parse_response(&[7, 0, 1, 0]), Some((7, None)));
        assert_eq!(parse_response(&[7, 1, 50, b'x']), None);
    }
}
