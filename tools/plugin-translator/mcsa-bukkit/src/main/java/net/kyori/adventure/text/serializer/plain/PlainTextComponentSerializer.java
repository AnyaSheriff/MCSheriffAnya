package net.kyori.adventure.text.serializer.plain;

import java.util.Objects;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.TextComponent;
import net.kyori.adventure.text.serializer.ComponentSerializer;
import ru.mcsa.bukkit.Text;

// https://jd.advntr.dev/text-serializer-plain/4.25.0/net/kyori/adventure/text/serializer/plain/PlainTextComponentSerializer.html
public interface PlainTextComponentSerializer extends ComponentSerializer<Component, TextComponent, String> {
    static PlainTextComponentSerializer plainText() { return Plain.INSTANCE; }

    @Override default TextComponent deserialize(String input) { return new Text(input); }

    @Override default String serialize(Component component) {
        StringBuilder out = new StringBuilder();
        serialize(out, component);
        return out.toString();
    }

    void serialize(StringBuilder out, Component component);
}

final class Plain implements PlainTextComponentSerializer {
    static final Plain INSTANCE = new Plain();
    private Plain() {}

    @Override public void serialize(StringBuilder out, Component component) {
        if (!(Objects.requireNonNull(component) instanceof Text)) {
            throw new IllegalArgumentException("Неизвестный компонент");
        }
        out.append(((Text) component).plain());
    }
}
