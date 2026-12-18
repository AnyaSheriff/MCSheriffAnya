package probe.consumer;

import net.fabricmc.api.DedicatedServerModInitializer;
import org.slf4j.LoggerFactory;
import probe.library.ScoreCard;

public final class UnsupportedConsumer implements DedicatedServerModInitializer {
    @Override public void onInitializeServer() {
        long clock = ScoreCard.unsupportedClock();
        LoggerFactory.getLogger("score_negative").info("unexpected library clock/" + clock);
    }
}
