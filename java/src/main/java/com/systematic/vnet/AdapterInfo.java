// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.vnet;

import com.systematic.api.VirtualPort;

/**
 * A console/metrics snapshot of one microserver adapter. Built on the fly by {@link VirtualNetwork#list};
 * {@code lastHeartbeatAgeMs} is relative to the {@code nowMs} passed in (null if no heartbeat yet).
 */
public record AdapterInfo(String server, VirtualPort virtualPort, String coreKind, String mcVersion,
                          boolean connected, Long lastHeartbeatAgeMs, long bytesIn, long bytesOut,
                          int sessions) {
}
