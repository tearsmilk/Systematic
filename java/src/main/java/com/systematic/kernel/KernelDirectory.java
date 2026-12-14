// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.kernel;

import com.systematic.api.VirtualPort;
import com.systematic.transfer.ServerDirectory;
import com.systematic.transfer.TargetFacts;
import com.systematic.transfer.TransferDecision;
import com.systematic.transfer.TransferTarget;
import com.systematic.transfer.Transfers;
import com.systematic.vnet.VirtualNetwork;

import java.util.Map;
import java.util.function.LongSupplier;

/**
 * The kernel's {@link ServerDirectory}: resolves a transfer target against the live virtual network and the
 * per-server accepted client versions. Held by the gateway. Synchronizes on the shared {@code vnet} monitor.
 */
final class KernelDirectory implements ServerDirectory {
    private final VirtualNetwork vnet;
    /** server name -> {mcVersion, accepts} from config, for the version gate (either may be null). */
    private final Map<String, String[]> accepts;
    private final LongSupplier clockMs;
    private final long staleMs;

    KernelDirectory(VirtualNetwork vnet, Map<String, String[]> accepts, LongSupplier clockMs, long staleMs) {
        this.vnet = vnet;
        this.accepts = accepts;
        this.clockMs = clockMs;
        this.staleMs = staleMs;
    }

    @Override
    public TransferDecision resolve(TransferTarget target, int clientProtocol) {
        long now = clockMs.getAsLong();
        String name;
        Integer vp;
        boolean available;
        boolean acceptsClient;
        synchronized (vnet) {
            if (target instanceof TransferTarget.Name n) {
                VirtualPort p = vnet.virtualPortOf(n.name());
                name = (p == null) ? null : n.name();
                vp = (p == null) ? null : p.value();
            } else {
                int port = ((TransferTarget.VirtualPort) target).port();
                name = vnet.byVirtualPort(port);
                vp = port;
            }
            available = name != null && vnet.isAvailable(name, now, staleMs);
            if (name != null) {
                String[] gate = accepts.getOrDefault(name, new String[]{null, null});
                acceptsClient = Kernel.versionAccepts(gate[0], gate[1], clientProtocol);
            } else {
                acceptsClient = false;
            }
        }
        TargetFacts facts = new TargetFacts(name != null, name, vp, available, acceptsClient, false);
        return Transfers.decide(target, facts);
    }
}
