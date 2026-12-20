package net.kyori.adventure.text;

import java.util.Objects;
import java.util.function.BiFunction;
import java.util.function.Function;
import java.util.regex.MatchResult;
import java.util.regex.Pattern;
import net.kyori.adventure.util.Buildable;
import ru.mcsa.bukkit.Replacements;

// Открытые сигнатуры Adventure 4.25.0.
// https://jd.advntr.dev/api/4.25.0/net/kyori/adventure/text/TextReplacementConfig.Builder.html
public interface TextReplacementConfig extends Buildable<TextReplacementConfig, TextReplacementConfig.Builder> {
    static Builder builder() { return new Replacements.Plan(); }
    Pattern matchPattern();

    interface Condition {
        PatternReplacementResult shouldReplace(MatchResult result, int matchCount, int replaced);
    }

    interface Builder extends Buildable.Builder<TextReplacementConfig> {
        Builder match(Pattern pattern);
        default Builder match(String expression) { return match(Pattern.compile(expression)); }
        default Builder matchLiteral(String text) { return match(Pattern.compile(text, Pattern.LITERAL)); }
        Builder condition(Condition condition);
        default Builder once() { return times(1); }
        default Builder times(int limit) {
            return condition((hit, seen, changed) -> changed >= limit
                    ? PatternReplacementResult.STOP : PatternReplacementResult.REPLACE);
        }
        Builder replacement(BiFunction<MatchResult, TextComponent.Builder, ComponentLike> transform);
        default Builder replacement(Function<TextComponent.Builder, ComponentLike> transform) {
            Objects.requireNonNull(transform);
            return replacement((hit, text) -> transform.apply(text));
        }
        default Builder replacement(ComponentLike value) {
            Component fixed = value == null ? null : value.asComponent();
            return replacement((hit, text) -> fixed);
        }
        default Builder replacement(String value) {
            return replacement(value == null ? null : Component.text(value));
        }
    }
}
