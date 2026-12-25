//! Why an operation on the tree fails.

use std::fmt;

/// Why an operation on the tree failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The instance has no such property.
    NotAMember {
        /// The name that was looked up.
        member: String,
        /// The instance's class.
        class: String,
        /// The instance's full name.
        name: String,
    },
    /// The instance's parent can no longer change: it was destroyed, or it is the root.
    ParentLocked {
        /// The instance's name.
        name: String,
        /// The name of the parent that was asked for, if any.
        new_parent: Option<String>,
    },
    /// The new parent is the instance itself.
    OwnParent {
        /// The instance's full name.
        name: String,
    },
    /// The new parent is one of the instance's descendants.
    CircularParent {
        /// The instance's name.
        name: String,
        /// The full name of the parent that was asked for.
        target: String,
    },
    /// The class is unknown or cannot be created.
    UnableToCreate {
        /// The class that was asked for.
        class: String,
    },
    /// The class is unknown or is not a service.
    NotAService {
        /// The class that was asked for.
        class: String,
    },
    /// The property cannot be set.
    ReadOnly {
        /// The property.
        property: String,
    },
    /// The value is of the wrong type for the property.
    WrongType {
        /// The property.
        property: String,
        /// The type name the property wants.
        expected: String,
        /// The type name of the value given.
        got: String,
    },
    /// The id names an instance that has been released, or one of another `DataModel`.
    StaleInstance,
    /// Only a destroyed instance with no children can be released.
    NotReleasable,
    /// Listeners kept firing signals for more rounds than the limit.
    FlushDepthExceeded {
        /// The limit that was reached.
        limit: usize,
    },
    /// The `DataModel` was already borrowed when `flush` needed it.
    Busy,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotAMember {
                member,
                class,
                name,
            } => write!(f, "{member} is not a valid member of {class} \"{name}\""),
            Error::ParentLocked { name, new_parent } => write!(
                f,
                "The Parent property of {name} is locked, current parent: NULL, new parent {}",
                new_parent.as_deref().unwrap_or("NULL")
            ),
            Error::OwnParent { name } => write!(f, "Attempt to set {name} as its own parent"),
            Error::CircularParent { name, target } => write!(
                f,
                "Attempt to set parent of {name} to {target} would result in circular reference"
            ),
            Error::UnableToCreate { class } => {
                write!(f, "Unable to create an Instance of type \"{class}\"")
            }
            Error::NotAService { class } => write!(f, "'{class}' is not a valid Service name"),
            Error::ReadOnly { property } => {
                write!(
                    f,
                    "Unable to assign property {property}. Property is read only"
                )
            }
            Error::WrongType {
                property,
                expected,
                got,
            } => write!(
                f,
                "Unable to assign property {property}. {expected} expected, got {got}"
            ),
            Error::StaleInstance => write!(f, "The instance no longer exists"),
            Error::NotReleasable => write!(
                f,
                "Only a destroyed instance with no children can be released"
            ),
            Error::FlushDepthExceeded { limit } => {
                write!(f, "Maximum event re-entrancy depth exceeded ({limit})")
            }
            Error::Busy => write!(f, "The DataModel is in use"),
        }
    }
}

impl std::error::Error for Error {}
