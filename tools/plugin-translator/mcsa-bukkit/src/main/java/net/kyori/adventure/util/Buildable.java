package net.kyori.adventure.util;

import net.kyori.adventure.builder.AbstractBuilder;

public interface Buildable<R, B extends Buildable.Builder<R>> {
    B toBuilder();

    interface Builder<R> extends AbstractBuilder<R> {
        @Override R build();
    }
}
