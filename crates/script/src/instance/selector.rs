//! The selectors of `Instance:QueryDescendants` and `CollectionService:CreateCollection`:
//! reading one, and finding what it matches.
//!
//! ```text
//! list      = chain { "," chain }
//! chain     = [ ">" | ">>" ] filters { ( ">" | ">>" ) filters }
//! filters   = filter { filter }
//! filter    = Class | "." Tag | "#" Name | "[" Property op value "]"
//!           | "[" "$" Attribute [ op value ] "]"
//!           | ":not(" list ")" | ":has(" list ")" | ":in-radius(" studs "," list ")"
//! op        = "=" | ">" | "<" | ">=" | "<="
//! ```

use placewright_core::value::vector::{length, sub};
use placewright_core::{model, DataModel, EnumKey, InstanceId, Value};

use crate::instance::attributes;

/// How an instance in a chain stands to the one before it.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Step {
    Child,
    Descendant,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Compare {
    Is,
    Above,
    Below,
    AtLeast,
    AtMost,
}

/// What a property or an attribute is compared with.
#[derive(Debug)]
struct Test {
    compare: Compare,
    text: String,
    quoted: bool,
}

#[derive(Debug)]
enum Filter {
    Class(String),
    Tag(String),
    Name(String),
    Property(String, Test),
    Attribute(String, Option<Test>),
    Not(Selector),
    Has(Selector),
    InRadius(f32, Selector),
}

type Chain = Vec<(Step, Vec<Filter>)>;

/// A selector: an instance it matches matches one of its chains.
#[derive(Debug)]
pub(crate) struct Selector(Vec<Chain>);

// ----- Reading -----

struct Reader<'a> {
    whole: &'a str,
    rest: &'a str,
}

type Read<T> = Result<T, String>;

impl<'a> Reader<'a> {
    fn wrong<T>(&self) -> Read<T> {
        let at = self.whole.len() - self.rest.len();
        Err(format!(
            "Invalid selector \"{}\": unexpected {} at character {}",
            self.whole,
            match self.rest.chars().next() {
                Some(c) => format!("'{c}'"),
                None => "end".to_owned(),
            },
            self.whole[..at].chars().count() + 1,
        ))
    }

    fn space(&mut self) {
        self.rest = self.rest.trim_start();
    }

    fn take(&mut self, text: &str) -> bool {
        match self.rest.strip_prefix(text) {
            Some(rest) => {
                self.rest = rest;
                true
            }
            None => false,
        }
    }

    fn need(&mut self, text: &str) -> Read<()> {
        self.space();
        if self.take(text) {
            Ok(())
        } else {
            self.wrong()
        }
    }

    fn word_where(&mut self, allowed: impl Fn(char) -> bool) -> Read<&'a str> {
        let end = self.rest.find(|c| !allowed(c)).unwrap_or(self.rest.len());
        let (word, rest) = self.rest.split_at(end);
        if word.is_empty() {
            return self.wrong();
        }
        self.rest = rest;
        Ok(word)
    }

    fn word(&mut self) -> Read<String> {
        let word = self.word_where(|c| c.is_alphanumeric() || matches!(c, '_' | '-'))?;
        Ok(word.to_owned())
    }

    fn step(&mut self) -> Option<Step> {
        self.space();
        if self.take(">>") {
            Some(Step::Descendant)
        } else if self.take(">") {
            Some(Step::Child)
        } else {
            None
        }
    }

    fn list(&mut self) -> Read<Selector> {
        let mut chains = vec![self.chain()?];
        loop {
            self.space();
            if !self.take(",") {
                return Ok(Selector(chains));
            }
            chains.push(self.chain()?);
        }
    }

    fn chain(&mut self) -> Read<Chain> {
        let first = self.step().unwrap_or(Step::Descendant);
        let mut chain = vec![(first, self.filters()?)];
        while let Some(step) = self.step() {
            chain.push((step, self.filters()?));
        }
        Ok(chain)
    }

    fn filters(&mut self) -> Read<Vec<Filter>> {
        self.space();
        let mut filters = Vec::new();
        loop {
            let filter = match self.rest.chars().next() {
                Some('.') => {
                    self.take(".");
                    Filter::Tag(self.word()?)
                }
                Some('#') => {
                    self.take("#");
                    Filter::Name(self.word()?)
                }
                Some('[') => self.brackets()?,
                Some(':') => self.pseudo()?,
                Some(c) if filters.is_empty() && (c.is_alphabetic() || c == '_') => {
                    Filter::Class(self.word()?)
                }
                _ if filters.is_empty() => return self.wrong(),
                _ => return Ok(filters),
            };
            filters.push(filter);
        }
    }

    fn brackets(&mut self) -> Read<Filter> {
        self.need("[")?;
        self.space();
        let of_script = self.take("$");
        // An attribute's name may hold periods and slashes too.
        let name = self.word_where(|c| {
            c.is_alphanumeric() || matches!(c, '_' | '-') || (of_script && matches!(c, '.' | '/'))
        })?;
        let name = name.to_owned();
        self.space();
        if of_script && self.take("]") {
            return Ok(Filter::Attribute(name, None));
        }
        let compare = if self.take(">=") {
            Compare::AtLeast
        } else if self.take("<=") {
            Compare::AtMost
        } else if self.take(">") {
            Compare::Above
        } else if self.take("<") {
            Compare::Below
        } else if self.take("=") {
            Compare::Is
        } else {
            return self.wrong();
        };
        self.space();
        let quote = self.rest.chars().next().filter(|c| matches!(c, '"' | '\''));
        let text = match quote {
            Some(quote) => {
                self.rest = &self.rest[1..];
                let Some(end) = self.rest.find(quote) else {
                    self.rest = "";
                    return self.wrong();
                };
                let text = &self.rest[..end];
                self.rest = &self.rest[end + 1..];
                text
            }
            None => {
                self.word_where(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '+'))?
            }
        };
        let test = Test {
            compare,
            text: text.to_owned(),
            quoted: quote.is_some(),
        };
        self.need("]")?;
        Ok(if of_script {
            Filter::Attribute(name, Some(test))
        } else {
            Filter::Property(name, test)
        })
    }

    fn pseudo(&mut self) -> Read<Filter> {
        let filter = if self.take(":not(") {
            Filter::Not(self.list()?)
        } else if self.take(":has(") {
            Filter::Has(self.list()?)
        } else if self.take(":in-radius(") {
            self.space();
            let studs = self.word_where(|c| c.is_ascii_digit() || c == '.')?;
            let Ok(studs) = studs.parse() else {
                return self.wrong();
            };
            self.need(",")?;
            Filter::InRadius(studs, self.list()?)
        } else {
            return self.wrong();
        };
        self.need(")")?;
        Ok(filter)
    }
}

// ----- Matching -----

impl Test {
    fn holds(&self, model: &DataModel, value: &Value) -> bool {
        let number = match value {
            Value::Number(n) => Some(*n),
            Value::Int(n) => Some(*n as f64),
            _ => None,
        };
        if let Some(number) = number {
            let Some(than) = self.text.parse::<f64>().ok().filter(|_| !self.quoted) else {
                return false;
            };
            return match self.compare {
                // A property may be a narrower number than what is written.
                Compare::Is => number == than || number == f64::from(than as f32),
                Compare::Above => number > than,
                Compare::Below => number < than,
                Compare::AtLeast => number >= than,
                Compare::AtMost => number <= than,
            };
        }
        if self.compare != Compare::Is {
            return false;
        }
        match value {
            Value::Bool(flag) => !self.quoted && self.text == flag.to_string(),
            Value::String(text) => **text == *self.text,
            // A text attribute is kept as bytes.
            Value::Bytes(text) => **text == *self.text.as_bytes(),
            Value::Enum(item) => {
                let key = EnumKey::Number(item.value);
                let item = model.class_db().enum_item(&item.enum_name, key);
                item.is_some_and(|item| *item.name == *self.text)
            }
            _ => false,
        }
    }
}

impl Selector {
    /// Reads a selector, or says what is wrong with it.
    pub(crate) fn parse(text: &str) -> Result<Selector, String> {
        let mut reader = Reader {
            whole: text,
            rest: text,
        };
        let selector = reader.list()?;
        reader.space();
        if reader.rest.is_empty() {
            Ok(selector)
        } else {
            reader.wrong()
        }
    }

    /// The instances under `scope` it matches, each once, parents before their children.
    pub(crate) fn find(&self, model: &DataModel, scope: InstanceId) -> Vec<InstanceId> {
        let mut found = model.descendants(scope).unwrap_or_default();
        found.retain(|id| self.matches(model, scope, *id));
        found
    }

    /// Whether what it matches may change with no more than a part moving.
    pub(crate) fn follows_motion(&self) -> bool {
        self.0.iter().flatten().any(|(_, filters)| {
            filters.iter().any(|filter| match filter {
                Filter::InRadius(..) => true,
                Filter::Not(inner) | Filter::Has(inner) => inner.follows_motion(),
                Filter::Property(name, _) => {
                    name.starts_with("Assembly") || matches!(&**name, "CFrame" | "Position")
                }
                _ => false,
            })
        })
    }

    fn matches(&self, model: &DataModel, scope: InstanceId, id: InstanceId) -> bool {
        self.0
            .iter()
            .any(|chain| chain_matches(chain, model, scope, id))
    }
}

/// Whether `id` ends a chain that starts under `scope`.
fn chain_matches(
    chain: &[(Step, Vec<Filter>)],
    model: &DataModel,
    scope: InstanceId,
    id: InstanceId,
) -> bool {
    let Some(((step, filters), before)) = chain.split_last() else {
        return true;
    };
    if !filters.iter().all(|filter| filter.passes(model, scope, id)) {
        return false;
    }
    let above = |id: &InstanceId| model.parent(*id).ok().flatten();
    let mut ancestors = std::iter::successors(above(&id), above);
    if before.is_empty() {
        return match step {
            Step::Child => ancestors.next() == Some(scope),
            Step::Descendant => ancestors.any(|above| above == scope),
        };
    }
    match step {
        Step::Child => ancestors
            .next()
            .is_some_and(|parent| parent != scope && chain_matches(before, model, scope, parent)),
        Step::Descendant => ancestors
            .take_while(|above| *above != scope)
            .any(|above| chain_matches(before, model, scope, above)),
    }
}

impl Filter {
    fn passes(&self, model: &DataModel, scope: InstanceId, id: InstanceId) -> bool {
        let of = model.read(id);
        match self {
            Filter::Class(class) => of.is(class),
            Filter::Tag(tag) => model.tags(id).is_ok_and(|tags| tags.has(tag)),
            Filter::Name(name) => model.name(id).is_ok_and(|found| *found == **name),
            Filter::Property(name, test) => {
                crate::instance::scriptable(model, id, name).is_some()
                    && of
                        .value(name)
                        .is_some_and(|value| test.holds(model, &value))
            }
            Filter::Attribute(name, test) => {
                let value = attributes::value(model, id, name);
                match (value, test) {
                    (Some(value), Some(test)) => test.holds(model, &value),
                    (value, _) => value.is_some(),
                }
            }
            Filter::Not(inner) => !inner.matches(model, scope, id),
            Filter::Has(inner) => {
                let below = model.descendants(id).unwrap_or_default();
                below
                    .into_iter()
                    .any(|below| inner.matches(model, id, below))
            }
            Filter::InRadius(studs, inner) => {
                if !of.is("BasePart") {
                    return false;
                }
                let place = |id| model::pivot(model, id).position;
                let here = of.cframe("CFrame").map(|frame| frame.position);
                inner.find(model, scope).into_iter().any(|other| {
                    model.is_a(other, "PVInstance") == Ok(true)
                        && here.is_some_and(|here| length(sub(here, place(other))) <= *studs)
                })
            }
        }
    }
}

/// Whether any class has a property of the name, for telling a misspelled one.
pub(crate) fn is_property_somewhere(model: &DataModel, name: &str) -> bool {
    let mut classes = model.class_db().classes();
    matches!(name, "Name" | "Parent")
        || classes.any(|class| class.own_properties().any(|own| *own.name == *name))
}
