// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.transfer;

/** The outcome of the transfer policy. A {@link Reject} reason is always Russian, shown to the player. */
public sealed interface TransferDecision {

    record Proceed(String server, int virtualPort) implements TransferDecision {
    }

    record Reject(String reason) implements TransferDecision {
    }

    /** Whether the transfer is allowed. */
    default boolean isProceed() {
        return this instanceof Proceed;
    }

    static TransferDecision reject(String reason) {
        return new Reject(reason);
    }
}
