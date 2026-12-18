package probe.consumer;

import net.fabricmc.api.DedicatedServerModInitializer;
import probe.library.ScoreMarker;
import probe.library.ScorePoint;

public final class RecordConsumer implements DedicatedServerModInitializer {
    @Override public void onInitializeServer() {
        main(new String[0]);
    }

    // Тот же класс запускаем на Java без сервера для получения эталона.
    public static void main(String[] args) {
        ScorePoint first = new ScorePoint("Мира", 4294967299L, 6);
        ScorePoint second = new ScorePoint(null, -9L, -3);
        ScorePoint again = new ScorePoint("Мира");
        if (again.key() != first.key() || again.score() != first.score()) return;
        Object alias = first;
        Object empty = new ScorePoint.Empty();
        if (alias == again || !(alias instanceof Record) || !(alias instanceof ScoreMarker)
                || !(empty instanceof Record) || empty instanceof ScoreMarker) return;
        Class<?> type = ScorePoint.class;
        if (!type.isRecord() || type.isArray() || Record.class.isRecord() || !ScorePoint.Empty.class.isRecord()
                || !type.isInstance(alias) || !ScoreMarker.class.isInstance(alias) || type.isInstance(null)
                || type.isInstance(empty) || !Record.class.isInstance(empty) || type.cast(null) != null
                || type.cast(alias) != first || !type.getName().equals("probe.library.ScorePoint")
                || !ScorePoint.Empty.class.getName().equals("probe.library.ScorePoint$Empty")) return;
        ScorePoint[] points = { first, second, again, null };
        if (!ScoreMarker[].class.isInstance(points) || !ScorePoint[].class.isArray()
                || ScorePoint[].class.isRecord() || !int[].class.getName().equals("[I")) return;
        Record[] view = points;
        Record[] clone = view.clone();
        System.arraycopy(view, 0, points, 1, 3);
        if (points.length != 4 || points[0] != first || points[1] != first || points[2] != second
                || points[3] != again || clone[1] != second || clone[3] != null
                || !(clone instanceof ScorePoint[]) || !(clone instanceof ScoreMarker[])
                || !(clone instanceof Cloneable) || !(clone instanceof java.io.Serializable)) return;
        Record[] copy = new Record[2];
        System.arraycopy(clone, 1, copy, 0, 2);
        copy[1] = (Record) empty;
        if (copy[0] != second || copy[1] != empty || copy instanceof ScorePoint[]) return;
        ScorePoint.Pair direct = new ScorePoint.Pair(9, -4);
        ScorePoint.Pair delegated = new ScorePoint.Pair(5);
        System.out.println("record/" + first.name() + "/" + first.key() + "/" + first.score()
                + "/" + second.name() + "/" + second.key() + "/" + second.score()
                + "/" + again.name() + "/" + ScorePoint.total() + "/" + direct.y() + "/" + delegated.y());
    }
}
