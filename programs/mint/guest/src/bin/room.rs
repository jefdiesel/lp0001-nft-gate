// SPDX-License-Identifier: MIT OR Apache-2.0
//! LP-0001 S1 stand-in room counter guest: one actor per run.

lee_core::actor_entrypoint!(raw mint_program::room::handle_message);
