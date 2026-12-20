package probe.rights;

public final class ModHttp implements net.fabricmc.api.ModInitializer {
    @Override public void onInitialize() throws Exception {
        Operations.http("weather");
    }
}
