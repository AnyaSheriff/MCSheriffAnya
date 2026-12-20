package net.kyori.adventure.text.serializer.legacy;

import java.util.LinkedHashMap;
import java.util.Map;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.TextComponent;
import ru.mcsa.bukkit.Text;

// Открытый API Adventure 4.25.0. Существующие JAR вызывают методы
// через invokeinterface, даже если используют только готовую фабрику.
// https://jd.advntr.dev/text-serializer-legacy/4.25.0/net/kyori/adventure/text/serializer/legacy/LegacyComponentSerializer.html
public interface LegacyComponentSerializer
        extends net.kyori.adventure.text.serializer.ComponentSerializer<Component, TextComponent, String> {
    char SECTION_CHAR = '§';
    char AMPERSAND_CHAR = '&';
    char HEX_CHAR = '#';

    static LegacyComponentSerializer legacy(char marker) { return builder().character(marker).build(); }
    static LegacyComponentSerializer legacyAmpersand() { return legacy(AMPERSAND_CHAR); }
    static LegacyComponentSerializer legacySection() { return legacy(SECTION_CHAR); }
    static Builder builder() { return new LegacyBuilder(); }
    @Override TextComponent deserialize(String value);
    @Override String serialize(Component value);

    interface Builder {
        Builder character(char marker);
        Builder hexColors();
        Builder useUnusualXRepeatedCharacterHexFormat();
        LegacyComponentSerializer build();
    }
}

final class LegacySerializer implements LegacyComponentSerializer {
    private final Map<String, TextComponent> cache = new LinkedHashMap<>();
    private final char marker;
    private final boolean hexColors;
    private final boolean repeatedHex;

    LegacySerializer(char marker, boolean hexColors, boolean repeatedHex) {
        this.marker = marker;
        this.hexColors = hexColors;
        this.repeatedHex = repeatedHex;
    }

    public TextComponent deserialize(String value) {
        TextComponent found = cache.get(value);
        if (found != null) return found;
        TextComponent result = Text.legacy(value, marker);
        if (cache.size() >= 256) cache.remove(cache.keySet().iterator().next());
        cache.put(value, result);
        return result;
    }

    public String serialize(Component value) {
        if (!(value instanceof Text)) throw new IllegalArgumentException("Неизвестный компонент");
        return ((Text)value).toLegacy(marker, hexColors, repeatedHex);
    }
}

final class LegacyBuilder implements LegacyComponentSerializer.Builder {
    private char marker = '§';
    private boolean hexColors;
    private boolean repeatedHex;

    public LegacyComponentSerializer.Builder character(char marker) {
        this.marker = marker;
        return this;
    }

    public LegacyComponentSerializer.Builder hexColors() {
        hexColors = true;
        return this;
    }

    public LegacyComponentSerializer.Builder useUnusualXRepeatedCharacterHexFormat() {
        repeatedHex = true;
        return this;
    }

    public LegacyComponentSerializer build() {
        return new LegacySerializer(marker, hexColors, repeatedHex);
    }
}
