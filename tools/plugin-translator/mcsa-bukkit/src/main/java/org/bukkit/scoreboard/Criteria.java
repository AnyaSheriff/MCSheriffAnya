package org.bukkit.scoreboard;

// https://jd.papermc.io/paper/1.21.11/org/bukkit/scoreboard/Criteria.html
// Пока ядро обновляет вручную заданные плагином очки.
public interface Criteria {
    Criteria DUMMY = new Criteria() {
        public String getName() { return "dummy"; }
        public boolean isReadOnly() { return false; }
        public RenderType getDefaultRenderType() { return RenderType.INTEGER; }
    };

    static Criteria create(String name) {
        if (DUMMY.getName().equals(name)) return DUMMY;
        throw new UnsupportedOperationException("Поддерживается критерий dummy");
    }

    String getName();
    boolean isReadOnly();
    RenderType getDefaultRenderType();
}
