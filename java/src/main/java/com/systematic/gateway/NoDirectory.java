// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.gateway;

import com.systematic.transfer.ServerDirectory;
import com.systematic.transfer.TransferDecision;
import com.systematic.transfer.TransferTarget;

/** A directory that always refuses transfers (the default when the kernel wires none). */
public final class NoDirectory implements ServerDirectory {
    @Override
    public TransferDecision resolve(TransferTarget target, int clientProtocol) {
        return TransferDecision.reject("переходы между серверами сейчас недоступны");
    }
}
