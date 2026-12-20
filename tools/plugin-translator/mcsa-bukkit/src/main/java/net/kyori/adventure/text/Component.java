package net.kyori.adventure.text;
import java.util.List;
import java.util.function.Consumer;
import net.kyori.adventure.text.format.*;
import ru.mcsa.bukkit.Replacements;
public interface Component extends ComponentLike {
 static TextComponent empty(){return text("");} static TextComponent text(String text){return new ru.mcsa.bukkit.Text(text);}
 static TextComponent newline(){return text("\n");}
 static TextComponent text(String text,TextColor color){return new ru.mcsa.bukkit.Text(text).color(color);}
 static TextComponent.Builder text() { return empty().toBuilder(); }
 default Component asComponent(){return this;}
 default Component append(ComponentLike other) { return append(other.asComponent()); }
 List<Component> children();
 default Component replaceText(Consumer<TextReplacementConfig.Builder> configure) {
  TextReplacementConfig.Builder plan = TextReplacementConfig.builder();
  configure.accept(plan);
  return replaceText(plan.build());
 }
 default Component replaceText(TextReplacementConfig config) { return Replacements.apply(this, config); }
 Component append(Component child); Component color(TextColor color); Component decoration(TextDecoration decoration,boolean state);
}
