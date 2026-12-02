//! Stateful Brush session backend. Kept separate so its Brush dependency does
//! not enter restricted VFS shells or change their execution authority.
pub mod brush_compat;
pub mod shell;
