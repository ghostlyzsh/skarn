#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Ty {
    Void,
    Int,
    Double,
    Text,
    Bool,
    Any,
}