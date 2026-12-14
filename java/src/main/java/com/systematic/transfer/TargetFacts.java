// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.transfer;

/**
 * Facts about a transfer target, gathered by the kernel from the virtual network and server config. The
 * input to the pure {@link Transfers#decide} policy: the kernel does the I/O, the decision stays testable.
 * {@code serverName}/{@code virtualPort} may be null when the target did not resolve.
 */
public record TargetFacts(boolean exists, String serverName, Integer virtualPort,
                          boolean backendAvailable, boolean acceptsClient, boolean alreadyThere) {
}
