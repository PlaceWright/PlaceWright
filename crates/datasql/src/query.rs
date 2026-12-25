//! A query and the values bound to it, for any database.

/// A value bound to a query.
#[derive(Clone, Debug, PartialEq)]
pub enum Bound {
    Number(i64),
    Flag(bool),
    Text(String),
}

impl From<i64> for Bound {
    fn from(value: i64) -> Bound {
        Bound::Number(value)
    }
}

impl From<bool> for Bound {
    fn from(value: bool) -> Bound {
        Bound::Flag(value)
    }
}

impl From<&str> for Bound {
    fn from(value: &str) -> Bound {
        Bound::Text(value.to_owned())
    }
}

/// A query built a piece at a time. Its values are bound, never written into the text,
/// and stand there as `$1`, `$2` and so on, which SQLite and Postgres both read.
pub struct Query {
    sql: String,
    bound: Vec<Bound>,
}

impl Query {
    pub fn new(sql: &str) -> Query {
        Query {
            sql: sql.to_owned(),
            bound: Vec::new(),
        }
    }

    /// Adds SQL, which must never hold anything a game gave.
    pub fn push(&mut self, sql: &str) -> &mut Query {
        self.sql.push_str(sql);
        self
    }

    /// Adds a value.
    pub fn bind(&mut self, value: impl Into<Bound>) -> &mut Query {
        self.bound.push(value.into());
        self.sql.push_str(&format!("${}", self.bound.len()));
        self
    }

    /// The text, and the values in the order of their numbers.
    pub fn into_parts(self) -> (String, Vec<Bound>) {
        (self.sql, self.bound)
    }
}
