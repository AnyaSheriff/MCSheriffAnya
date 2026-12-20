package org.bukkit.scoreboard;

import net.kyori.adventure.text.Component;

public interface Objective {
    String getName();
    Scoreboard getScoreboard();
    Score getScore(String entry);
    String getDisplayName();
    void setDisplayName(String name);
    Component displayName();
    void displayName(Component name);
    Criteria getTrackedCriteria();
    String getCriteria();
    RenderType getRenderType();
    void setDisplaySlot(DisplaySlot slot);
    DisplaySlot getDisplaySlot();
    void unregister();
}
