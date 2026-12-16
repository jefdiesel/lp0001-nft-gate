// SPDX-License-Identifier: MIT OR Apache-2.0
//! Stand-in Room program for LP-0001 S1 question 4: maintains `(total, after_cutoff)` entry
//! counters using LEZ's clock program, and answers `ReadState` for other programs.

use borsh::BorshDeserialize as _;
use lee_core::program::{ReceiveInput, Response, StateReply, SyncMessage};
use mint_core::{
    clock_wire::{clock_actor, ClockMessage, ClockReply},
    PendingBump, RoomMessage, RoomState,
};

/// Guest entry point for the stand-in room program.
pub fn handle_message(input: &ReceiveInput) -> Response {
    if input.from.is_none() {
        return root(input);
    }
    if input.from == Some(clock_actor()) {
        return clock_reply(input);
    }
    read_state(input)
}

fn root(input: &ReceiveInput) -> Response {
    let message =
        RoomMessage::try_from_slice(&input.message).expect("room: root message must decode");
    match message {
        RoomMessage::Bump { count, cutoff_ms } => {
            assert!(input.is_authorized(), "room: bump must be authorized");
            assert!(count > 0, "room: bump count must be positive");
            let mut state = RoomState::decode(&input.pre_state);
            assert!(state.pending_bump.is_none(), "room: bump already pending");
            state.pending_bump = Some(PendingBump { count, cutoff_ms });
            Response::set_state(state.encode()).send_sync(
                clock_actor(),
                &ClockMessage::ReadTimestamp { granularity: 1 },
            )
        }
        RoomMessage::ReadState => panic!("room: ReadState is refused as a transaction root"),
    }
}

fn clock_reply(input: &ReceiveInput) -> Response {
    let mut state = RoomState::decode(&input.pre_state);
    let pending = state
        .pending_bump
        .take()
        .expect("room: unexpected clock reply");
    let reply = ClockReply::try_from_slice(&input.message).expect("room: clock reply must decode");
    let ClockReply::Timestamp(now_ms) = reply else {
        panic!("room: expected clock Timestamp reply");
    };
    state.total = state
        .total
        .checked_add(pending.count)
        .expect("room: total overflows");
    if now_ms >= pending.cutoff_ms {
        state.after_cutoff = state
            .after_cutoff
            .checked_add(pending.count)
            .expect("room: after_cutoff overflows");
    }
    Response::set_state(state.encode())
}

fn read_state(input: &ReceiveInput) -> Response {
    let message = RoomMessage::try_from_slice(&input.message).expect("room: message must decode");
    match message {
        RoomMessage::ReadState => {
            let reader = input.from.expect("room: ReadState needs a sender");
            Response::keep_state()
                .send(SyncMessage::new(reader, &StateReply::from(input)).with_lent_grant(input))
        }
        RoomMessage::Bump { .. } => panic!("room: Bump is accepted only as a transaction root"),
    }
}
