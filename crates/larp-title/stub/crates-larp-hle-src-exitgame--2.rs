/// The Exit item's binding as the interface file holds it: a string (`fd ff`,
/// length with its NUL), the item's other fields, then the item's name.
/// Empty without the title data (the slot is never ours then, so nothing
/// looks for it).
const EXIT_BINDING: &[u8] = b"";
