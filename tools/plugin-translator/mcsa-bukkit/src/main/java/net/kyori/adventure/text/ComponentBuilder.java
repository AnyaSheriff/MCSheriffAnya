package net.kyori.adventure.text;

import net.kyori.adventure.text.format.TextColor;
import net.kyori.adventure.text.format.TextDecoration;
import net.kyori.adventure.util.Buildable;

public interface ComponentBuilder<C extends BuildableComponent<C, B>, B extends ComponentBuilder<C, B>>
        extends Buildable.Builder<C>, ComponentLike {
    @Override C build();
    @Override default Component asComponent() { return build(); }
    B append(Component child);
    default B append(ComponentLike child) { return append(child.asComponent()); }
    B color(TextColor color);
    B decoration(TextDecoration decoration, boolean state);
}
