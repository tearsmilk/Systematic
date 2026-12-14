// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.transfer;

/**
 * The seam between an abstract transfer target and concrete kernel state. The kernel implements this over
 * its virtual network (availability, virtual ports) and per-server accepted-version lists; the gateway holds
 * it and calls {@link #resolve} when a player runs a transfer command. A typical implementation gathers
 * {@link TargetFacts} and delegates to {@link Transfers#decide}.
 */
public interface ServerDirectory {
    /** Resolves {@code target} for a client on protocol {@code clientProtocol} into a transfer decision. */
    TransferDecision resolve(TransferTarget target, int clientProtocol);
}
