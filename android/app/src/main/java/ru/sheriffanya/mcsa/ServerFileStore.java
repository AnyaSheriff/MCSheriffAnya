package ru.sheriffanya.mcsa;

import android.os.ParcelFileDescriptor;
import android.system.ErrnoException;
import android.system.Os;
import android.system.StructStat;
import static android.system.OsConstants.*;
import java.io.*;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.*;

/** Только files/server. Вызывать на рабочем потоке; внешние потоки закрывает их владелец. */
final class ServerFileStore {
    static final int MAX_TEXT_BYTES=256*1024;
    static final long MAX_IMPORT_BYTES=1024L*1024*1024;
    private static final String OPERATION="Работа с файлами сервера…";
    private final File home;

    ServerFileStore(File filesDir) { home=filesDir; }

    static final class Entry {
        final String name,path;
        final boolean directory;
        final long size,modified;
        private final long device,inode;
        Entry(String parent,String name,StructStat stat) {
            this.name=name;path=parent.isEmpty()?name:parent+"/"+name;
            directory=S_ISDIR(stat.st_mode);size=directory?0:stat.st_size;
            modified=stat.st_mtime;
            device=stat.st_dev;inode=stat.st_ino;
        }
    }

    static final class EditSnapshot {
        final String path,text;
        private final long device,inode;
        private EditSnapshot(String path,String text,StructStat stat) {
            this.path=path;this.text=text;device=stat.st_dev;inode=stat.st_ino;
        }
    }

    private interface Action<T> { T run(String path,FileDescriptor parent) throws IOException,ErrnoException; }

    private static boolean validName(String name) {
        if(name.isEmpty()||name.equals(".")||name.equals("..")||name.endsWith(".bak")||name.endsWith(".new")||name.startsWith(".mcsa")||name.indexOf('/')>=0
                ||name.indexOf('\\')>=0||name.indexOf(':')>=0||name.length()>255) return false;
        for(int i=0;i<name.length();i++) if(Character.isISOControl(name.charAt(i))) return false;
        return StandardCharsets.UTF_8.newEncoder().canEncode(name)
                &&name.getBytes(StandardCharsets.UTF_8).length<=255;
    }

    static String child(String parent,String name) throws IOException {
        if(parent==null||name==null||!validName(name)) throw new IOException("Недопустимое имя файла или папки.");
        String path=parent.isEmpty()?name:parent+"/"+name;
        components(path,false);
        return path;
    }

    private static StructStat lookup(String path) throws ErrnoException {
        try { return Os.lstat(path); }
        catch(ErrnoException e) { if(e.errno==ENOENT) return null;throw e; }
    }

    private static boolean regular(StructStat stat) {
        return stat!=null&&S_ISREG(stat.st_mode)&&stat.st_nlink==1;
    }

    private static boolean matches(StructStat stat,long device,long inode) {
        return stat!=null&&stat.st_dev==device&&stat.st_ino==inode;
    }

    private static IOException changed() { return new IOException("Файл или папка изменились. Открой заново."); }

    // В API 24 нет публичного openat. Проходим по одному имени от открытого каталога:
    // замена родителя ссылкой не перенаправит ни запись, ни уборку временного файла.
    private static ParcelFileDescriptor directory(String path) throws ErrnoException,IOException {
        StructStat before=lookup(path);
        if(before==null||!S_ISDIR(before.st_mode)) throw new IOException("Папка недоступна.");
        FileDescriptor fd=Os.open(path,O_RDONLY|O_NOFOLLOW|O_NONBLOCK,0);
        try {
            StructStat opened=Os.fstat(fd);
            if(!S_ISDIR(opened.st_mode)||!matches(opened,before.st_dev,before.st_ino)) throw changed();
            return ParcelFileDescriptor.dup(fd);
        } finally { Os.close(fd); }
    }

    private static String base(ParcelFileDescriptor dir) { return "/proc/self/fd/"+dir.getFd(); }

    private static String[] components(String path,boolean listing) throws IOException {
        if(path==null||path.length()>1016||path.getBytes(StandardCharsets.UTF_8).length>1016
                ||(!listing&&path.isEmpty())) throw new IOException("Недопустимый путь.");
        String[] parts=path.isEmpty()?new String[0]:path.split("/",-1);
        if(parts.length>32) throw new IOException("Слишком глубокая папка.");
        for(String part:parts) if(!validName(part)) throw new IOException("Недопустимый путь.");
        return parts;
    }

    private <T> T access(String path,boolean listing,Action<T> action) throws IOException {
        String[] parts=components(path,listing);
        synchronized(HostState.LOCK) {
            if(!HostState.idle()) throw new IOException("Останови сервер и дождись завершения других операций.");
            HostState.operation=OPERATION;HostState.revision++;
        }
        try {
            if(lookup(new File(home,"import.transaction").getPath())!=null)
                throw new IOException("Сначала заверши восстановление сервера.");
            recoverImport(home);
            String root=new File(home,"server").getPath();
            if(lookup(root)==null) throw new IOException("Папка сервера ещё не создана.");
            ParcelFileDescriptor dir=directory(root);
            try {
                int count=listing?parts.length:parts.length-1;
                for(int i=0;i<count;i++) {
                    ParcelFileDescriptor previous=dir;
                    dir=directory(base(previous)+"/"+parts[i]);
                    previous.close();
                }
                return action.run(listing?base(dir):base(dir)+"/"+parts[count],dir.getFileDescriptor());
            } finally { dir.close(); }
        } catch(ErrnoException e) {
            throw new IOException("Не удалось выполнить операцию. Проверь имя, тип файла и свободное место.",e);
        } finally {
            synchronized(HostState.LOCK) {
                if(OPERATION.equals(HostState.operation)) HostState.operation=null;
                HostState.revision++;
            }
        }
    }

    List<Entry> list(String path) throws IOException {
        return access(path,true,(dir,parent)->{
            String[] names=new File(dir).list();
            if(names==null) throw new IOException("Не удалось прочитать папку.");
            List<Entry> entries=new ArrayList<>();
            for(String name:names) {
                try { child(path,name); } catch(IOException invalid) { continue; }
                StructStat stat=lookup(dir+"/"+name);
                if(stat!=null&&(S_ISDIR(stat.st_mode)||regular(stat))) entries.add(new Entry(path,name,stat));
            }
            entries.sort((a,b)->a.directory==b.directory?a.name.compareToIgnoreCase(b.name):a.directory?-1:1);
            return entries;
        });
    }

    private static StructStat copyOut(String path,OutputStream out,long limit) throws IOException,ErrnoException {
        StructStat before=lookup(path);
        if(!regular(before)) throw new IOException("Выбери обычный файл.");
        FileDescriptor fd=Os.open(path,O_RDONLY|O_NOFOLLOW|O_NONBLOCK,0);
        try {
            StructStat stat=Os.fstat(fd);
            if(!regular(stat)||!matches(stat,before.st_dev,before.st_ino)) throw changed();
            if(stat.st_size>limit) throw new IOException("Для редактора нужен файл до 256 КиБ.");
            byte[] buffer=new byte[32768];
            int n;
            while((n=Os.read(fd,buffer,0,buffer.length))>0) {
                if(n>limit) throw new IOException("Файл слишком большой.");
                limit-=n;out.write(buffer,0,n);
            }
            return stat;
        } finally { Os.close(fd); }
    }

    private static void checkText(String text) throws IOException {
        for(int i=0;i<text.length();i++) {
            char c=text.charAt(i);
            if(Character.isISOControl(c)&&c!='\n'&&c!='\r'&&c!='\t')
                throw new IOException("Двоичный файл нельзя редактировать.");
        }
    }

    private static EditSnapshot textAt(String path,String relative) throws IOException,ErrnoException {
        ByteArrayOutputStream bytes=new ByteArrayOutputStream();
        StructStat stat=copyOut(path,bytes,MAX_TEXT_BYTES);
        String text;
        try { text=StandardCharsets.UTF_8.newDecoder().decode(ByteBuffer.wrap(bytes.toByteArray())).toString(); }
        catch(java.nio.charset.CharacterCodingException e) { throw new IOException("Файл не в UTF-8.",e); }
        checkText(text);return new EditSnapshot(relative,text,stat);
    }

    EditSnapshot readSnapshot(String path) throws IOException {
        return access(path,false,(p,parent)->textAt(p,path));
    }

    String readText(String path) throws IOException { return readSnapshot(path).text; }

    void exportFile(String path,OutputStream out) throws IOException {
        access(path,false,(p,parent)->{ copyOut(p,out,Long.MAX_VALUE);return null; });
    }
    interface OutputFactory { OutputStream open() throws IOException; }
    void exportFile(String path,OutputFactory factory) throws IOException {
        access(path,false,(p,parent)->{
            try(OutputStream out=factory.open()) {
                if(out==null) throw new IOException("Выбранный файл недоступен.");
                copyOut(p,out,Long.MAX_VALUE);out.flush();
            }
            return null;
        });
    }

    void createDirectory(String path) throws IOException {
        access(path,false,(p,parent)->{ Os.mkdir(p,0700);syncParent(parent);return null; });
    }

    void createFile(String path) throws IOException {
        importFile(path,new ByteArrayInputStream(new byte[0]));
    }

    void importFile(String path,InputStream in) throws IOException {
        access(path,false,(p,parent)->{
            if(lookup(p)!=null) throw new IOException("Такое имя уже занято.");
            publish(p,parent,in,null,path);return null;
        });
    }

    void saveText(String path,String original,String text) throws IOException {
        EditSnapshot snapshot=readSnapshot(path);
        if(!snapshot.text.equals(original)) throw changed();
        saveText(snapshot,text);
    }

    void saveText(EditSnapshot snapshot,String text) throws IOException {
        access(snapshot.path,false,(p,parent)->{
            if(text==null||text.length()>MAX_TEXT_BYTES||!StandardCharsets.UTF_8.newEncoder().canEncode(text))
                throw new IOException("Нужен текст UTF-8 до 256 КиБ.");
            checkText(text);
            byte[] bytes=text.getBytes(StandardCharsets.UTF_8);
            if(bytes.length>MAX_TEXT_BYTES) throw new IOException("Текст больше 256 КиБ.");
            publish(p,parent,new ByteArrayInputStream(bytes),snapshot,snapshot.path);return null;
        });
    }

    private static void syncParent(FileDescriptor parent) throws IOException {
        try { Os.fsync(parent); }
        catch(ErrnoException e) { throw new IOException("Изменения внесены, но синхронизация папки не удалась. Обнови список.",e); }
    }

    // Старые ядра Android 7 не имеют renameat2. Создаём файл строго через O_EXCL.
    // До окончания записи журнал в приватной папке блокирует запуск сервера.
    private static final String JOURNAL="file-import.pending";
    static void recoverImport(File home) throws IOException {
        File journal=new File(home,JOURNAL);
        if(!journal.exists()) return;
        try(DataInputStream data=new DataInputStream(new FileInputStream(journal));
            ParcelFileDescriptor baseDir=directory(home.getPath())) {
            String[] parts=components(data.readUTF(),false);
            long device=data.readLong(),inode=data.readLong();
            ParcelFileDescriptor dir=directory(new File(home,"server").getPath());
            try {
                for(int i=0;i<parts.length-1;i++) {
                    ParcelFileDescriptor previous=dir;
                    dir=directory(base(previous)+"/"+parts[i]);previous.close();
                }
                String path=base(dir)+"/"+parts[parts.length-1];
                StructStat target=lookup(path);
                if(regular(target)&&matches(target,device,inode)&&(target.st_mode&0777)==0) {
                    Os.remove(path);syncParent(dir.getFileDescriptor());
                }
                Os.remove(journal.getPath());syncParent(baseDir.getFileDescriptor());
            } finally { dir.close(); }
        } catch(ErrnoException e) { throw new IOException("Не удалось завершить прерванный импорт.",e); }
    }

    private void legacyCopy(String temp,String path,String relative,FileDescriptor parent,StructStat staged) throws IOException,ErrnoException {
        File journal=new File(home,JOURNAL),draft=new File(home,JOURNAL+".tmp");
        try(ParcelFileDescriptor baseDir=directory(home.getPath())) {
            FileDescriptor input=Os.open(temp,O_RDONLY|O_NOFOLLOW|O_NONBLOCK,0);
            try {
                if(!matches(Os.fstat(input),staged.st_dev,staged.st_ino)) throw changed();
                // Пока журнал не записан, остаётся только доступный пустой файл.
                // Снимать права и писать данные можно лишь после синхронизации журнала.
                FileDescriptor output=Os.open(path,O_CREAT|O_EXCL|O_WRONLY|O_NOFOLLOW,0600);
                StructStat target=null;
                boolean committed=false;
                try {
                    target=Os.fstat(output);
                    try(FileOutputStream file=new FileOutputStream(draft);DataOutputStream data=new DataOutputStream(file)) {
                        data.writeUTF(relative);data.writeLong(target.st_dev);data.writeLong(target.st_ino);
                        data.flush();file.getFD().sync();
                    }
                    Os.rename(draft.getPath(),journal.getPath());syncParent(baseDir.getFileDescriptor());
                    Os.fchmod(output,0);Os.fsync(output);syncParent(parent);
                    byte[] buffer=new byte[65536];int n;long total=0;
                    while((n=Os.read(input,buffer,0,buffer.length))>0) {
                        for(int offset=0;offset<n;) {
                            int written=Os.write(output,buffer,offset,n-offset);
                            if(written<=0) throw new IOException("Ошибка записи файла.");
                            offset+=written;
                        }
                        total+=n;
                    }
                    if(total!=staged.st_size||!matches(lookup(path),target.st_dev,target.st_ino)) throw changed();
                    Os.fsync(output);Os.fchmod(output,0600);committed=true;
                    Os.fsync(output);syncParent(parent);
                    Os.remove(journal.getPath());syncParent(baseDir.getFileDescriptor());
                } finally {
                    try {
                        if(!committed&&target!=null&&matches(lookup(path),target.st_dev,target.st_ino)) Os.remove(path);
                    } finally { Os.close(output); }
                }
            } finally { Os.close(input); }
        }
    }

    private void publish(String path,FileDescriptor parent,InputStream in,EditSnapshot original,String relative) throws IOException,ErrnoException {
        String temp=path.substring(0,path.lastIndexOf('/')+1)+".mcsa-"+UUID.randomUUID()+".part";
        FileDescriptor fd=Os.open(temp,O_WRONLY|O_CREAT|O_EXCL|O_NOFOLLOW,0600);
        StructStat created=null;
        boolean renamed=false;
        try {
            try {
                created=Os.fstat(fd);
                if(!regular(created)) throw changed();
                byte[] buffer=new byte[32768];
                long total=0;
                int n;
                while((n=in.read(buffer))!=-1) {
                    if(n<=0||n>buffer.length) throw new IOException("Ошибка чтения файла.");
                    total+=n;
                    if(total>MAX_IMPORT_BYTES) throw new IOException("Для импорта выбери файл до 1 ГиБ.");
                    for(int offset=0;offset<n;) {
                        int written=Os.write(fd,buffer,offset,n-offset);
                        if(written<=0) throw new IOException("Ошибка записи файла.");
                        offset+=written;
                    }
                }
                Os.fsync(fd);
            } finally { Os.close(fd); }
            StructStat staged=lookup(temp);
            if(!regular(staged)||!matches(staged,created.st_dev,created.st_ino)) throw changed();
            if(original!=null) {
                EditSnapshot now=textAt(path,original.path);
                if(now.device!=original.device||now.inode!=original.inode||!now.text.equals(original.text)) throw changed();
                StructStat target=lookup(path);
                if(!regular(target)||!matches(target,original.device,original.inode)) throw changed();
                Os.rename(temp,path);renamed=true;
            } else {
                int start=path.lastIndexOf('/')+1;
                try { NativeFileOps.publish(parent,temp.substring(start),path.substring(start)); }
                catch(ErrnoException e) {
                    if(e.errno!=ENOSYS&&e.errno!=EOPNOTSUPP&&e.errno!=EINVAL) throw e;
                    legacyCopy(temp,path,relative,parent,staged);return;
                }
                renamed=true;
                StructStat result=lookup(path);
                if(!regular(result)||!matches(result,created.st_dev,created.st_ino)) throw changed();
            }
        } finally {
            try {
                if(!renamed&&created!=null) {
                    StructStat leftover=lookup(temp);
                    if(leftover!=null) {
                        if(!matches(leftover,created.st_dev,created.st_ino)) throw changed();
                        Os.remove(temp);
                    }
                }
            } catch(ErrnoException|IOException e) {
                throw new IOException("Не удалось очистить временный файл.",e);
            } finally { syncParent(parent); }
        }
    }

    void delete(String path) throws IOException {
        components(path,false);
        int slash=path.lastIndexOf('/');
        for(Entry entry:list(slash<0?"":path.substring(0,slash))) {
            if(entry.path.equals(path)) { delete(entry);return; }
        }
        throw changed();
    }

    void delete(Entry entry) throws IOException {
        access(entry.path,false,(p,parent)->{
            StructStat stat=lookup(p);
            if(!matches(stat,entry.device,entry.inode)||(entry.directory?!S_ISDIR(stat.st_mode):!regular(stat)))
                throw changed();
            try { Os.remove(p); }
            catch(ErrnoException e) {
                if(e.errno==ENOTEMPTY) throw new IOException("Можно удалить только пустую папку.",e);
                throw e;
            }
            syncParent(parent);
            return null;
        });
    }
}
