package org.bukkit.event;
public abstract class Event {
 public enum Result {DENY,DEFAULT,ALLOW}
 private final boolean async;
 protected Event(){this(false);}
 protected Event(boolean async){this.async=async;}
 public final boolean isAsynchronous(){return async;}
 public String getEventName(){return getClass().getSimpleName();}
}
