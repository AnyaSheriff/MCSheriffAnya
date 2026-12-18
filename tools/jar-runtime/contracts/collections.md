# Коллекции Java SE 25

Список из 108 допустимых сигнатур и ссылки на открытый справочник Oracle
собраны в [collections.json](collections.json). Поддерживаются конструкторы
без аргументов и с начальной ёмкостью от 0 до 256.

| Тип | Доступные операции |
| --- | --- |
| [ArrayList](https://docs.oracle.com/en/java/javase/25/docs/api/java.base/java/util/ArrayList.html) и [List](https://docs.oracle.com/en/java/javase/25/docs/api/java.base/java/util/List.html) | Добавление, чтение, замена, поиск и удаление. Методы для начала и конца списка |
| [HashSet](https://docs.oracle.com/en/java/javase/25/docs/api/java.base/java/util/HashSet.html) и [Set](https://docs.oracle.com/en/java/javase/25/docs/api/java.base/java/util/Set.html) | Добавление без повторов, проверка наличия и удаление |
| [HashMap](https://docs.oracle.com/en/java/javase/25/docs/api/java.base/java/util/HashMap.html) и [Map](https://docs.oracle.com/en/java/javase/25/docs/api/java.base/java/util/Map.html) | Проверка ключа и значения, чтение, запись, условная замена и удаление |

Все три изменяемых типа поддерживают `size`, `isEmpty` и `clear`. Общие операции
списка и множества доступны также через
[Collection](https://docs.oracle.com/en/java/javase/25/docs/api/java.base/java/util/Collection.html).
У списка `remove(int)` возвращает удалённый элемент, а `remove(Object)`
возвращает признак удаления первого совпадения. У словаря `getOrDefault`
сохраняет явный `null`, тогда как `putIfAbsent` может его заменить.

## Неизменяемые списки

Для подсказок команды можно вернуть пустой список через
[Collections.emptyList()](https://docs.oracle.com/en/java/javase/25/docs/api/java.base/java/util/Collections.html#emptyList())
или один вариант через
[Collections.singletonList(value)](https://docs.oracle.com/en/java/javase/25/docs/api/java.base/java/util/Collections.html#singletonList(T)).
Сам метод `singletonList` допускает элемент `null`. Для подсказок нужны строки.

При сборке расширения для Java 9 и выше доступны все 12 перегрузок
[List.of](https://docs.oracle.com/en/java/javase/25/docs/api/java.base/java/util/List.html#of(E...)).
Можно передать от нуля до десяти отдельных элементов либо массив `String[]`
или `Object[]` длиной до 256. Порядок и повторы сохраняются. Ядро копирует
элементы массива в отдельный список. Изменение ячейки исходного массива
не меняет список. Если массив передан как один `Object`, он остаётся одним
элементом. `List.of` отклоняет `null` и при создании, и при поиске.

Такие списки поддерживают чтение и поиск. Попытка изменить список,
включая вызов `clear`, завершает обработчик с ошибкой.

## Перебор элементов

Цикл `for (T item : items)` поддерживается для списка, множества и
снимка модов Fabric. [Итератор](https://docs.oracle.com/en/java/javase/25/docs/api/java.base/java/util/Iterator.html)
предоставляет `hasNext()` и `next()`. В нём хранится ссылка на коллекцию,
поэтому сборщик мусора не удалит её до окончания чтения.
Если во время обхода коллекция изменилась, включая `List.set`, следующий
шаг останавливает обработчик с ошибкой. Удалять через итератор пока нельзя.

## Границы поддержки

- [Arrays.asList](https://docs.oracle.com/en/java/javase/25/docs/api/java.base/java/util/Arrays.html#asList(T...))
  пока не поддерживается. Для этого метода список и массив должны
  отражать изменения друг друга.
- До 256 элементов в коллекции. В общем лимите JAR запись словаря занимает
  две ячейки, элемент списка или множества занимает одну. Заявленная
  начальная ёмкость проверяется без предварительного выделения памяти.
- Для ключей, множества и поиска по значению доступны `null`, `String`,
  `UUID`, `Integer`, `Long` и `Boolean`. Список и словарь также хранят
  ссылки на объекты плагина как значения. Сборщик мусора обходит эти ссылки.
  Снимки игроков и событий сохранять напрямую нельзя.
- Поиск линейный. Проверки включены в лимит работы обработчика.
  Вызовы пользовательских `equals` и `hashCode`, представления
  словаря и операции с функциями не поддерживаются. Ошибки индекса, типа
  или размера останавливают вызов до изменения коллекции.
