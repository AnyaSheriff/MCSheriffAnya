package probe.consumer;

import net.fabricmc.api.DedicatedServerModInitializer;
import net.fabricmc.loader.api.FabricLoader;
import net.fabricmc.loader.api.ModContainer;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;
import net.fabricmc.fabric.api.event.lifecycle.v1.ServerTickEvents;
import probe.library.ScoreCard;
import probe.library.ScoreMarker;
import probe.library.FinishTick;
import probe.library.AccessOnly;

public final class LibraryConsumer implements DedicatedServerModInitializer, ScoreMarker {
    private static final Logger LOG = LoggerFactory.getLogger("score_consumer");

    @Override public void onInitializeServer() {
        FabricLoader loader = FabricLoader.getInstance();
        ModContainer library = loader.getModContainer("legacy_score").get();
        String id = library.getMetadata().getId();
        boolean alias = loader.isModLoaded("legacy_score") && library == loader.getModContainer("score_library").get();
        Object value = id;
        // Простая проверка типа не вызывает статический инициализатор.
        // У ScoreCard инициализатор понадобится ниже при первом вызове score.
        if (value instanceof AccessOnly || value instanceof ScoreCard) return;
        // Выделение массива тоже не должно вызвать инициализатор AccessOnly.
        AccessOnly[] dormant = new AccessOnly[1];
        if (dormant[0] != null || dormant.clone() == dormant) return;
        Class<?> token = AccessOnly.class;
        if (token != AccessOnly.class || token.isInstance(this)
                || AccessOnly.class.cast(null) != null || !AccessOnly[].class.isInstance(dormant)
                || !AccessOnly[].class.getName().equals("[Lprobe.library.AccessOnly;")) return;
        java.util.Map<Class<?>, String> names = new java.util.HashMap<>();
        names.put(token, "lazy");
        names.put(ScoreCard.class, "card");
        if (!"lazy".equals(names.get(AccessOnly.class)) || names.containsKey(String.class)) return;
        ServerTickEvents.END_SERVER_TICK.register(new FinishTick());
        int score = ScoreCard.score(id);
        ScoreCard card = new ScoreCard(score);
        if (!((Object) card instanceof ScoreMarker) || !((Object) this instanceof ScoreMarker)) return;
        ScoreMarker[] markers = new ScoreCard[] {card, null};
        Object[] aliasArray = markers.clone();
        markers[0] = null;
        if (aliasArray[0] != card || !(aliasArray instanceof ScoreCard[]) || aliasArray[1] != null) return;
        ScoreMarker[] pair = new ScoreMarker[] {this, card};
        if (pair instanceof ScoreCard[] || pair[0] != this || pair[1] != card) return;
        // Проба содержит один мод и одну библиотеку, в том числе при reload.
        if (!loader.getAllMods().iterator().next().getMetadata().getId().equals("score_consumer")) return;
        LOG.info("library proof/" + id + "/" + alias + "/" + score + "/" + card.render("Mira"));
    }
}
