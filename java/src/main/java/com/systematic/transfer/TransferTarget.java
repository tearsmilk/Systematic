// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.transfer;

/**
 * Where a player asks to be moved: a server name ({@code /server prison}) or a virtual port
 * ({@code /vp connect 1001}). Resolving the target to a concrete backend is the {@link ServerDirectory}'s job.
 */
public sealed interface TransferTarget {

    /** Transfer by server name, as configured (e.g. {@code "prison"}). */
    record Name(String name) implements TransferTarget {
    }

    /** Transfer by virtual port (a logical Systematic address, NOT an OS TCP port). */
    record VirtualPort(int port) implements TransferTarget {
    }
}
