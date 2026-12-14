// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.transfer;

/** A player awaiting transfer — a small helper for the kernel's "move player" console command. */
public record Pending(String uuid, TransferTarget target) {
}
