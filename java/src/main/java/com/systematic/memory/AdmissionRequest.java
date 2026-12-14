// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.memory;

/**
 * A request to admit a new microserver start, all in bytes. {@code reserved} and
 * {@code othersCommittedXmx} are caller-side bookkeeping (the caller is expected to subtract them from
 * the {@code systemAvailable} it passes to {@link Memory#admit}); the decision itself is made on
 * {@code requestXmx + headroom}.
 */
public record AdmissionRequest(long reserved, long othersCommittedXmx, long requestXmx, long headroom) {
}
