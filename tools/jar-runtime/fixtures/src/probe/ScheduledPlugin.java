package probe;

import org.bukkit.plugin.java.JavaPlugin;
import org.bukkit.scheduler.BukkitScheduler;
import org.bukkit.scheduler.BukkitTask;

// Одна последовательность проверяет обычное завершение, отмену по номеру,
// отмену из собственного обработчика и отмену других задач в том же такте.
public final class ScheduledPlugin extends JavaPlugin {
    private BukkitTask once, repeat, cleanup, sibling;
    private int count;

    private String state(BukkitTask task) {
        if (!task.isSync() || task.getOwner() != this) return "invalid";
        BukkitScheduler scheduler = getServer().getScheduler();
        int id = task.getTaskId();
        return scheduler.isQueued(id) + "/" + scheduler.isCurrentlyRunning(id) + "/" + task.isCancelled();
    }

    @Override public void onEnable() {
        BukkitScheduler scheduler = getServer().getScheduler();
        once = scheduler.runTask(this, () -> getLogger().info("sched once " + state(once)));
        repeat = scheduler.runTaskTimer(this, () -> {
            count++;
            getLogger().info("sched repeat " + count + " " + state(repeat));
            if (count == 2) {
                repeat.cancel();
                getLogger().info("sched self " + state(repeat));
                cleanup = getServer().getScheduler().runTask(this, () -> {
                    getServer().getScheduler().cancelTasks(this);
                    getLogger().info("sched done " + state(once) + " " + state(repeat)
                            + " " + state(sibling) + " " + state(cleanup));
                });
                sibling = getServer().getScheduler().runTask(this, () -> getLogger().info("sched unexpected"));
            }
        }, 1L, 2L);
        BukkitTask removed = scheduler.runTaskLater(this, () -> getLogger().info("sched unexpected"), 2L);
        scheduler.cancelTask(removed.getTaskId());
        getLogger().info("sched ready " + state(once) + " " + state(repeat) + " " + state(removed));
    }
}
