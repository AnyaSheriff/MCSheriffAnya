package org.bukkit.command;
public interface CommandSender extends net.kyori.adventure.audience.Audience, org.bukkit.permissions.Permissible { String getName(); void sendMessage(String message);
 default void sendMessage(String... messages) {
  for(String value:messages) java.util.Objects.requireNonNull(value);
  for(String value:messages) sendMessage(value);
 }
  default void sendMessage(net.kyori.adventure.text.Component message){sendMessage(((ru.mcsa.bukkit.Text)message).plain());} boolean isOp(); boolean hasPermission(String permission); }
