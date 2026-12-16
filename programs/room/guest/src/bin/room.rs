// SPDX-License-Identifier: MIT OR Apache-2.0
//! Logos Pioneers room guest (LP-0001 consumer v2): one actor per run.

lee_core::actor_entrypoint!(raw room_program::handle_message);
