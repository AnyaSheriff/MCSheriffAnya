package probe;

import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.PatternReplacementResult;
import net.kyori.adventure.text.TextReplacementConfig;
import net.kyori.adventure.text.format.NamedTextColor;
import net.kyori.adventure.text.serializer.plain.PlainTextComponentSerializer;

final class TextChecks {
    private TextChecks() {}

    static void verify() {
        var plain = PlainTextComponentSerializer.plainText();
        var input = Component.text("a.b.", NamedTextColor.RED)
                .append(Component.text(".c.", NamedTextColor.BLUE));
        var literal = TextReplacementConfig.builder().matchLiteral(".").times(3)
                .replacement("..").build();
        var replaced = input.replaceText(literal);
        if (!"a..b....c.".equals(plain.serialize(replaced))
                || !replaced.equals(input.replaceText(literal))
                || !"a.b..c.".equals(plain.serialize(input))
                || input.replaceText(b -> b.matchLiteral("none").replacement("x")) != input) {
            throw new IllegalStateException("Счётчик замены или изменение исходного текста");
        }
        var conditional = literal.toBuilder().condition((match, seen, changed) -> {
            if (seen == 1) return PatternReplacementResult.CONTINUE;
            if (changed >= 2) return PatternReplacementResult.STOP;
            return PatternReplacementResult.REPLACE;
        }).replacement("_").build();
        if (!"a.b__c.".equals(plain.serialize(input.replaceText(conditional)))) {
            throw new IllegalStateException("Условная замена в дочернем компоненте");
        }
        var grouped = Component.text("x42!", NamedTextColor.BLUE).replaceText(b -> b.match("x([0-9]+)")
                .replacement((hit, matched) -> matched.content(hit.group(1)).color(NamedTextColor.RED)));
        if (!"42!".equals(plain.serialize(grouped))
                || !grouped.children().get(0).equals(Component.text("42", NamedTextColor.RED))) {
            throw new IllegalStateException("Оформление фрагмента с группой");
        }
        if (!Component.text("new", NamedTextColor.RED).equals(Component.text("old", NamedTextColor.RED)
                .replaceText(b -> b.matchLiteral("old").once().replacement(Component.text("new"))))) {
            throw new IllegalStateException("Потерян цвет при полной замене");
        }
        if (!"AB".equals(plain.serialize(Component.text("AxB")
                .replaceText(b -> b.match("x").replacement((String) null))))) {
            throw new IllegalStateException("Удаление фрагмента");
        }
    }

    public static void main(String[] args) {
        verify();
    }
}
