package org.bukkit.permissions;

public interface Permissible extends ServerOperator {
    boolean hasPermission(String name);

    default boolean isPermissionSet(String name) {
        return ru.mcsa.bukkit.Permissions.assigned(name, isOp());
    }
}
