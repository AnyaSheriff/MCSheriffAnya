package ru.mcsa.bukkit;

import java.util.ArrayList;
import java.util.List;
import java.util.Objects;
import java.util.function.BiFunction;
import java.util.regex.MatchResult;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.ComponentLike;
import net.kyori.adventure.text.PatternReplacementResult;
import net.kyori.adventure.text.TextComponent;
import net.kyori.adventure.text.TextReplacementConfig;

// Одно правило можно применять к разным сообщениям. Счётчики относятся к одному
// обходу исходных компонентов, вставленный текст повторно не обрабатываем.
public final class Replacements implements TextReplacementConfig {
    private final Pattern pattern;
    private final Condition condition;
    private final BiFunction<MatchResult, TextComponent.Builder, ComponentLike> transform;

    public static final class Plan implements Builder {
        private Pattern pattern;
        private Condition condition = (hit, seen, changed) -> PatternReplacementResult.REPLACE;
        private BiFunction<MatchResult, TextComponent.Builder, ComponentLike> transform;

        @Override public Builder match(Pattern value) { pattern = Objects.requireNonNull(value); return this; }
        @Override public Builder condition(Condition value) { condition = Objects.requireNonNull(value); return this; }
        @Override public Builder replacement(BiFunction<MatchResult, TextComponent.Builder, ComponentLike> value) {
            transform = Objects.requireNonNull(value);
            return this;
        }
        @Override public TextReplacementConfig build() {
            if (pattern == null || transform == null) {
                throw new IllegalStateException("Задайте шаблон и замену текста");
            }
            return new Replacements(this);
        }
    }

    private Replacements(Plan plan) {
        pattern = plan.pattern;
        condition = plan.condition;
        transform = plan.transform;
    }

    @Override public Builder toBuilder() { return new Plan().match(pattern).condition(condition).replacement(transform); }
    @Override public Pattern matchPattern() { return pattern; }

    public static Component apply(Component input, TextReplacementConfig config) {
        if (!(config instanceof Replacements)) throw new IllegalArgumentException("Неизвестное правило замены");
        return ((Replacements) config).new Pass().visit(input);
    }

    private final class Pass {
        private int seen;
        private int changed;
        private boolean stopped;

        private Component visit(Component input) {
            if (stopped) return input;
            if (!(input instanceof Text)) throw new IllegalArgumentException("Неизвестный компонент");
            Text node = (Text) input;
            String value = node.content();
            List<Component> children = node.children();
            Matcher matcher = pattern.matcher(value);
            List<Component> parts = null;
            String prefix = value;
            int start = 0;
            while (matcher.find()) {
                MatchResult hit = matcher.toMatchResult();
                PatternReplacementResult action = Objects.requireNonNull(condition.shouldReplace(hit, ++seen, changed));
                if (action == PatternReplacementResult.STOP) {
                    stopped = true;
                    break;
                }
                if (action == PatternReplacementResult.CONTINUE) continue;
                if (parts == null) {
                    prefix = value.substring(0, hit.start());
                    parts = new ArrayList<>();
                } else if (start < hit.start()) {
                    parts.add(new Text(value.substring(start, hit.start())));
                }
                ComponentLike replacement = transform.apply(hit, Component.text().content(hit.group()));
                if (replacement != null) parts.add(replacement.asComponent());
                changed++;
                start = hit.end();
            }
            if (parts != null && start < value.length()) parts.add(new Text(value.substring(start)));
            for (int i = 0; i < children.size(); i++) {
                Component before = children.get(i);
                Component after = visit(before);
                if (parts == null && before != after) parts = new ArrayList<>(children.subList(0, i));
                if (parts != null) parts.add(after);
            }
            if (parts == null) return input;
            if (children.isEmpty() && prefix.isEmpty() && parts.size() == 1 && parts.get(0) instanceof Text) {
                return ((Text) parts.get(0)).inherit(node);
            }
            return node.withParts(prefix, parts);
        }
    }
}
