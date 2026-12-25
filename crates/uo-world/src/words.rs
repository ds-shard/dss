//! The words players say to the shard (RFC-0038 §3): Brazilian Portuguese, its language, first,
//! and English besides. Nobody has to type an accent: "Saldo", "essência" and "essencia" are
//! heard the same.

/// Writes [`Word`] from one list, so that no word is missing from what reads them all.
macro_rules! words {
    ($($(#[$doc:meta])* $word:ident: $($form:literal)|+;)+) => {
        /// Something a player asks for with a word of its own in a line.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub(crate) enum Word {
            $($(#[$doc])* $word,)+
        }

        impl Word {
            /// Every word, in the order of the list.
            pub(crate) const ALL: &'static [Self] = &[$(Self::$word),+];

            /// How it is said, as [`plain`] writes it: the Portuguese the shard's own lines
            /// teach first.
            pub(crate) const fn forms(self) -> &'static [&'static str] {
                match self {
                    $(Self::$word => &[$($form),+],)+
                }
            }
        }
    };
}

words! {
    /// A banker opens the bank box.
    Bank: "banco" | "bank";
    /// A banker tells the gold in it.
    Balance: "saldo" | "balance";
    /// A vendor shows its wares.
    Buy: "comprar" | "compro" | "compra" | "buy";
    /// A vendor makes an offer for what one carries.
    Sell: "vender" | "venda" | "sell";
    /// The exchange broker gives gold for magic stones.
    Exchange: "trocar" | "troca" | "cambio" | "exchange";
    /// The innkeeper gives a room.
    Rest: "descansar" | "descanso" | "rest";
    /// The priest mends a soul.
    Recover: "recuperar" | "recover";
    /// The priest takes an essence out.
    Remove: "remover" | "remova" | "remove";
    /// The Crown's collector tells what one owes.
    Tax: "imposto" | "impostos" | "tax";
    /// With [`Word::Tax`], pays it.
    Pay: "pagar" | "pago" | "pay";
    /// The blacksmith mends metal.
    Repair: "consertar" | "conserto" | "conserte" | "reparar" | "repair";
    /// The stablemaster keeps a pet.
    Stable: "guardar" | "estabulo" | "stable";
    /// The stablemaster gives a pet back.
    Claim: "buscar" | "claim";
    /// A guard or a guild officer hears a charge.
    Evidence: "prova" | "provas" | "denunciar" | "denuncia" | "evidence" | "report";
    /// The monument takes its offering.
    Offer: "oferecer" | "ofereco" | "oferenda" | "offer";
    /// The townsfolk tell a tale.
    News: "novidades" | "novidade" | "noticias" | "news";
    /// Whoever keeps a post says what it does.
    Help: "ajuda" | "help";
}

impl Word {
    /// Whether it asks somebody the shard plays, or the monument, to do something.
    pub(crate) const fn is_a_request(self) -> bool {
        !matches!(self, Self::Pay | Self::Help)
    }
}

/// `text` in lower case and without its accents: how what was said is compared.
pub(crate) fn plain(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            other => other,
        })
        .collect()
}

/// The words of `text`, [`plain`], without what stands between them.
fn split(text: &str) -> Vec<String> {
    plain(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect()
}

/// Whether `text` says one of `forms` (as [`plain`] writes them) as a word of its own, in any
/// case: "Banco!" says "banco", "banqueiro" does not.
pub(crate) fn says_one_of(text: &str, forms: &[&str]) -> bool {
    split(text)
        .iter()
        .any(|said| forms.contains(&said.as_str()))
}

/// Whether `text` says `word`, in any of its forms.
pub(crate) fn says(text: &str, word: Word) -> bool {
    says_one_of(text, word.forms())
}

/// Whether `text` is the order to do `word`, to `of` (as [`plain`] writes it), and nothing more:
/// "trocar", "Quero trocar minhas pedras, por favor", but not "vou trocar de arma" nor "trocar?".
/// Whoever takes stones for a word waits for this, and tells its price at anything else.
pub(crate) fn orders(text: &str, word: Word, of: &[&str]) -> bool {
    only_says(text, word, of) && !asks(text)
}

/// Whether `text` says `word` and nothing else than who wants it, how politely, and `of` what.
pub(crate) fn only_says(text: &str, word: Word, of: &[&str]) -> bool {
    // Not "me": "vou me trocar" is about clothes.
    const AROUND: &[&str] = &[
        "eu", "quero", "queria", "vou", "vim", "gostaria", "preciso", "de", "por", "favor", "o",
        "a", "os", "as", "meu", "minha", "meus", "minhas", "todo", "toda", "todos", "todas",
        "tudo", "agora", "i", "want", "need", "to", "would", "like", "please", "the", "my", "all",
        "ll", "now", "will", "senhor", "senhora", "padre",
    ];
    let said = split(text);
    let mut asked = false;
    let only = said.iter().map(String::as_str).all(|said| {
        let form = word.forms().contains(&said);
        asked |= form;
        form || AROUND.contains(&said) || of.contains(&said)
    });
    only && asked
}

/// What `text` names after `word`, without what stands before a name and after it, as [`plain`]
/// writes it: "rex" in "Quero buscar o meu Rex, por favor!".
pub(crate) fn named_after(text: &str, word: Word) -> Option<String> {
    let text = plain(text);
    let mut said = text.split_whitespace();
    said.find(|said| says(said, word))?;
    let name = said.collect::<Vec<_>>().join(" ");
    let marks = |c: char| !c.is_alphanumeric();
    let mut name = name.trim_end_matches(marks);
    while let Some(shorter) = ["por favor", "please", "agora", "now"]
        .iter()
        .find_map(|polite| name.strip_suffix(polite))
        .filter(|shorter| shorter.is_empty() || shorter.ends_with(marks))
    {
        name = shorter.trim_end_matches(marks);
    }
    let name = without_article(name);
    let name = ["meu ", "minha ", "my "]
        .iter()
        .find_map(|mine| name.strip_prefix(mine))
        .unwrap_or(name);
    (!name.is_empty()).then(|| name.to_string())
}

/// What `text` says right after `word`, up to the next space and without the marks at its end:
/// "0" in "please remove 0, father".
pub(crate) fn said_after(text: &str, word: Word) -> Option<String> {
    let text = plain(text);
    let mut said = text
        .split_whitespace()
        .map(|word| word.trim_end_matches(|c: char| !c.is_alphanumeric()));
    said.find(|said| word.forms().contains(said))?;
    said.next().map(str::to_string)
}

/// Whether `text` asks something, or says not to, instead of ordering it ("Tenho que pagar o
/// imposto", "trocar?", "Senhor, quanto custa recuperar", "Não quero pagar"): who takes stones
/// for a service tells its price then, and takes nothing.
pub(crate) fn asks(text: &str) -> bool {
    // "don" is what is left of "don't".
    const OPENINGS: &[&str] = &[
        "am", "are", "can", "could", "did", "do", "does", "don", "have", "is", "may", "must",
        "shall", "should", "what", "when", "where", "which", "who", "why", "will", "would",
        // Portuguese asks with the same words it states with, but these open no order.
        "cade", "como", "da", "devo", "onde", "porque", "posso", "pode", "qual", "quais", "quando",
        "que", "quem", "sera", "tem", "tenho",
    ];
    // Anywhere in the line: "nao" and "nunca" say not to, and "o imposto ja foi pago" that it is
    // done.
    const ANYWHERE: &[&str] = &[
        "how", "never", "nao", "nem", "nunca", "jamais", "foi", "quanto", "quanta", "quantos",
        "quantas",
    ];
    let said = split(text);
    text.contains('?')
        || said.iter().any(|word| ANYWHERE.contains(&word.as_str()))
        || match said.as_slice() {
            // "O que", "por que".
            [first, second, ..] if ["o", "por"].contains(&first.as_str()) => second == "que",
            [first, ..] => OPENINGS.contains(&first.as_str()),
            [] => false,
        }
}

/// `name` without the article it starts with: "um lobo" is called "lobo", "a horse" "horse".
pub(crate) fn without_article(name: &str) -> &str {
    ["um ", "uma ", "o ", "a ", "an ", "the "]
        .iter()
        .find_map(|article| name.strip_prefix(article))
        .unwrap_or(name)
}

/// Whether `text` cries for the guards. ModernUO's keyword matches anywhere; "guardas" is a word
/// of its own, for "aguardas" is none, and "guarda" alone is a cry, for "guarda isto" is none.
pub(crate) fn cries_for_guards(text: &str) -> bool {
    let said = split(text);
    said.iter()
        .any(|word| word == "guardas" || word.contains("guards"))
        || matches!(
            said.iter().map(String::as_str).collect::<Vec<_>>()[..],
            ["guarda"] | ["socorro", "guarda"]
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_is_heard_whole_in_any_case_and_without_its_accents() {
        for (said, word) in [
            ("Banco!", Word::Bank),
            ("quero ver meu BANCO, por favor", Word::Bank),
            ("I want my BANK please", Word::Bank),
            ("câmbio", Word::Exchange),
            ("Alguma notícia? Notícias!", Word::News),
            ("eu ofereço as pedras", Word::Offer),
        ] {
            assert!(says(said, word), "{said}");
        }
        assert!(!says("banqueiro", Word::Bank));
        assert!(!says("banker", Word::Bank));
        assert!(!says("", Word::Bank));
    }

    #[test]
    fn every_word_is_said_in_portuguese_first_and_belongs_to_one_request() {
        let mut heard = std::collections::BTreeMap::new();
        for &word in Word::ALL {
            assert!(word.forms().len() > 1, "{word:?} has one language");
            for &form in word.forms() {
                assert_eq!(plain(form), form, "{word:?} is never heard as {form:?}");
                assert_eq!(
                    heard.insert(form, word),
                    None,
                    "{form:?} asks for two things"
                );
            }
        }
    }

    #[test]
    fn a_question_is_no_order() {
        for asked in [
            "Tenho que pagar o imposto",
            "trocar?",
            "  O que eu ofereço",
            "Senhor, quanto custa recuperar",
            "Não quero pagar o imposto",
            "Nem pensar em trocar",
            "Nunca vou pagar o imposto",
            "Jamais vou oferecer nada",
            "o imposto já foi pago",
            "I will never pay",
            "Eu não vou pagar o imposto",
            "Dá para trocar aqui",
            "Por que oferecer pedras",
            "Do I have to pay the tax",
            "exchange?",
            "  What do I offer",
            "Sir, how much to recover",
            "Don't I have to pay the tax",
            "Have I got to pay the tax",
        ] {
            assert!(asks(asked), "{asked}");
        }
        for said in [
            "pagar imposto",
            "Vou pagar meu imposto",
            "Preciso recuperar",
            "o imposto, vou pagar",
            "trocar",
            "pay tax",
            "I'll pay my tax",
            "exchange",
            "I do offer",
            "domino",
            "",
        ] {
            assert!(!asks(said), "{said}");
        }
    }

    #[test]
    fn an_order_for_all_one_has_says_nothing_else() {
        let order = |text| orders(text, Word::Exchange, &["pedras", "magicas", "stones"]);
        for said in [
            "trocar",
            "Trocar!",
            "Quero trocar as minhas pedras mágicas, por favor",
            "exchange",
            "I want to exchange all my stones",
        ] {
            assert!(order(said), "{said}");
        }
        for said in [
            "vou trocar de arma",
            "preciso trocar de roupa",
            "boa troca",
            "vou me trocar",
            "Preciso me trocar!",
            "trocar?",
            "nunca trocar",
            "pedras",
            "",
        ] {
            assert!(!order(said), "{said}");
        }
    }

    #[test]
    fn a_name_after_a_word_loses_its_article_and_marks() {
        let named = |text| named_after(text, Word::Claim);
        for (said, name) in [
            ("buscar o Rex", Some("rex")),
            ("Buscar o Rex, por favor!", Some("rex")),
            ("buscar a minha égua agora", Some("egua")),
            ("buscar a Lagora", Some("lagora")),
            ("buscar, por favor", None),
            ("Quero buscar a Égua Preta!", Some("egua preta")),
            ("claim pack horse", Some("pack horse")),
            ("buscar", None),
            ("Buscar!", None),
            ("o Rex", None),
        ] {
            assert_eq!(named(said).as_deref(), name, "{said}");
        }
    }

    #[test]
    fn what_follows_a_word_is_read_without_its_marks() {
        let after = |text| said_after(text, Word::Remove);
        assert_eq!(after("Remover 12, padre!"), Some("12".to_string()));
        assert_eq!(after("please REMOVE 0"), Some("0".to_string()));
        assert_eq!(after("remover"), None);
        assert_eq!(after("0 remover"), None);
    }

    #[test]
    fn the_guards_hear_both_languages() {
        for cry in [
            "Guardas!",
            "GUARDS",
            "socorro, guardas!!",
            "Guarda!",
            "Socorro, guarda!",
        ] {
            assert!(cries_for_guards(cry), "{cry}");
        }
        for said in [
            "vou guardar isto",
            "o que aguardas",
            "guarda isto",
            "a guarda",
        ] {
            assert!(!cries_for_guards(said), "{said}");
        }
    }
}
