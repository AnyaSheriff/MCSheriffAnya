package ru.mcsa.bukkit;

import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.TextComponent;
import net.kyori.adventure.text.format.TextColor;
import net.kyori.adventure.text.format.TextDecoration;

final class TextBuilder implements TextComponent.Builder {
    private Text value;

    TextBuilder(Text value) { this.value = value; }
    @Override public Text build() { return value; }
    @Override public String content() { return value.content(); }
    @Override public TextBuilder content(String content) { value = value.content(content); return this; }
    @Override public TextBuilder append(Component child) { value = value.append(child); return this; }
    @Override public TextBuilder color(TextColor color) { value = value.color(color); return this; }
    @Override public TextBuilder decoration(TextDecoration decoration, boolean state) {
        value = value.decoration(decoration, state);
        return this;
    }
}
