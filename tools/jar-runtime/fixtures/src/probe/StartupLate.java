package probe;

import ru.mcsa.modapi.Context;
import ru.mcsa.modapi.Mod;

public final class StartupLate implements Mod {
    @Override public void initialize(Context context) {
        context.log("startup late armed");
        // До onStart эта команда в списке мода отсутствует.
        context.onStart(() -> {
            context.onCommand("startupcheck", 0, command -> context.reply(command, "startupcheck/aa_late"));
            context.log("startup late accepted");
        });
    }
}
