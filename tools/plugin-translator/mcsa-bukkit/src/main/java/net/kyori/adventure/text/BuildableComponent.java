package net.kyori.adventure.text;

import net.kyori.adventure.util.Buildable;

public interface BuildableComponent<C extends BuildableComponent<C, B>, B extends ComponentBuilder<C, B>>
        extends Component, Buildable<C, B> {
    @Override B toBuilder();
}
