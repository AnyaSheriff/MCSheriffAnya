package ru.mcsa.bukkit;

import java.util.AbstractSet;
import java.util.Collection;
import java.util.Iterator;
import java.util.LinkedHashSet;
import java.util.Set;
import java.util.function.Predicate;

/**
 * Фильтр мог выбрать всех присутствующих, например только автора на пустом сервере.
 * Явный отбор фиксирует получателей даже при неизменном составе. Простое чтение
 * оставляет обычную рассылку ядра.
 */
public final class ChatRecipients<E> extends AbstractSet<E> {
    private final Set<E> players;
    private boolean selected;

    public ChatRecipients(Collection<? extends E> online) {
        players = new LinkedHashSet<>(online);
    }

    public static boolean selected(Set<?> set) {
        return !(set instanceof ChatRecipients<?>) || ((ChatRecipients<?>) set).selected;
    }

    @Override public int size() { return players.size(); }
    @Override public boolean contains(Object o) { return players.contains(o); }
    @Override public void clear() { selected = true; players.clear(); }
    @Override public boolean add(E e) { selected = true; return players.add(e); }
    @Override public boolean remove(Object e) { selected = true; return players.remove(e); }
    @Override public boolean addAll(Collection<? extends E> c) { selected = true; return players.addAll(c); }
    @Override public boolean removeAll(Collection<?> c) { selected = true; return players.removeAll(c); }
    @Override public boolean retainAll(Collection<?> c) { selected = true; return players.retainAll(c); }
    @Override public boolean removeIf(Predicate<? super E> p) { selected = true; return players.removeIf(p); }

    @Override public Iterator<E> iterator() {
        Iterator<E> source = players.iterator();
        return new Iterator<E>() {
            @Override public boolean hasNext() { return source.hasNext(); }
            @Override public E next() { return source.next(); }
            @Override public void remove() { source.remove(); selected = true; }
        };
    }
}
