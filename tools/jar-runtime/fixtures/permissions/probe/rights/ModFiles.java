package probe.rights;

public final class ModFiles implements net.fabricmc.api.ModInitializer {
    @Override public void onInitialize() throws Exception {
        Operations.file("maps");
    }
}
