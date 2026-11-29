//! The administrator's routes on a server holding several people's vaults:
//! the people, their devices, the server's settings, the shared models, the
//! backup, usage -- never anybody's vault.
//!
//! Reached only through the administrator's socket (checked by the peer's
//! credentials) or with an administrator's token. No route here ever calls
//! a person's `Service::call`.
//!
//! CONTRACT STUB (multi-user, wave 2): the admin owner writes the routes.
