package ru.sheriffanya.mcsa;

import android.system.Os;
import androidx.test.platform.app.InstrumentationRegistry;
import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import static org.junit.Assert.*;
import java.io.*;
import java.util.*;

public final class ServerFileStoreTest {
    private File home,root;
    private ServerFileStore store;

    @Before public void setup() {
        home=new File(InstrumentationRegistry.getInstrumentation().getTargetContext().getCacheDir(),
                "files-fixture-"+UUID.randomUUID());
        root=new File(home,"server");
        assertTrue(root.mkdirs());
        store=new ServerFileStore(home);
    }

    @After public void cleanup() throws Exception {
        if(home!=null&&home.exists()) removeFixture(home);
    }

    private void removeFixture(File file) throws Exception {
        if(android.system.OsConstants.S_ISDIR(Os.lstat(file.getPath()).st_mode)) {
            File[] files=file.listFiles();assertNotNull(files);
            for(File item:files) removeFixture(item);
        }
        assertTrue(file.delete());
    }

    private interface Attempt { void run() throws IOException; }
    private static void rejected(Attempt attempt) {
        try { attempt.run();fail("Операция должна быть запрещена"); }
        catch(IOException expected) { /* отказ */ }
    }

    private static List<String> names(List<ServerFileStore.Entry> entries) {
        List<String> names=new ArrayList<>();
        for(ServerFileStore.Entry entry:entries) names.add(entry.name);
        return names;
    }

    @Test public void explorerRussianNamesNumbersAndSearch() throws Exception {
        store.createDirectory("Я10");store.createDirectory("Я2");
        for(String name:new String[]{"ёж10","Ёж2","жук","еда"}) store.createFile(name);
        List<ServerFileStore.Entry> source=store.list("");
        List<String> original=names(source);
        assertEquals(Arrays.asList("Я2","Я10","еда","Ёж2","ёж10","жук"),names(ExplorerOrder.apply(source,"",0)));
        assertEquals(Arrays.asList("Я10","Я2","жук","ёж10","Ёж2","еда"),names(ExplorerOrder.apply(source,"",1)));
        assertEquals(Arrays.asList("Ёж2","ёж10"),names(ExplorerOrder.apply(source,"ЁЖ",0)));
        assertEquals(Collections.singletonList("ёж10"),names(ExplorerOrder.apply(source,"Ж1",0)));
        assertEquals(Collections.singletonList("Я2"),names(ExplorerOrder.apply(source,"я2",0)));
        assertTrue(ExplorerOrder.apply(source,"нет",0).isEmpty());
        assertEquals(original,names(source));
    }

    @Test public void explorerNewestAndLargestKeepFoldersFirst() throws Exception {
        store.createDirectory("папка");
        store.createFile("а");store.saveText("а","","123");
        store.createFile("б");store.saveText("б","","1");
        assertTrue(new File(root,"папка").setLastModified(1600000000000L));
        assertTrue(new File(root,"а").setLastModified(1600000001000L));
        assertTrue(new File(root,"б").setLastModified(1600000002000L));
        List<ServerFileStore.Entry> source=store.list("");
        List<ServerFileStore.Entry> newest=ExplorerOrder.apply(source,"",2);
        assertEquals(Arrays.asList("папка","б","а"),names(newest));
        assertEquals(1600000000L,newest.get(0).modified);
        assertEquals(1600000002L,newest.get(1).modified);
        assertEquals(Arrays.asList("папка","а","б"),names(ExplorerOrder.apply(source,"",3)));
    }

    @Test public void explorerPreservesOrderOfEquivalentNames() throws Exception {
        store.createFile("мир");
        android.system.StructStat stat=Os.stat(new File(root,"мир").getPath());
        List<ServerFileStore.Entry> source=Arrays.asList(new ServerFileStore.Entry("","мир",stat),
                new ServerFileStore.Entry("","Мир",stat));
        for(int sort=0;sort<=3;sort++) assertEquals(source,ExplorerOrder.apply(source,"",sort));
    }

    @Test public void interruptedImportOnlyRemovesIncompleteOriginal() throws Exception {
        File target=new File(root,"note");
        for(boolean complete:new boolean[]{false,true}) {
            try(FileOutputStream file=new FileOutputStream(target)) { file.write(42); }
            android.system.StructStat stat=Os.stat(target.getPath());
            if(!complete) Os.chmod(target.getPath(),0);
            try(DataOutputStream data=new DataOutputStream(new FileOutputStream(new File(home,"file-import.pending")))) {
                data.writeUTF("note");data.writeLong(stat.st_dev);data.writeLong(stat.st_ino);
            }
            new BackupStore(home).recoverForLaunch();
            assertEquals(complete,target.exists());
        }
        assertEquals("*",store.readText("note"));
    }

    @Test public void browseEditAndDeleteOnlyEmptyDirectories() throws Exception {
        store.createFile("a");
        store.createDirectory("мир");
        store.createFile("мир/заметки.txt");
        String path="мир/заметки.txt",text="Привет 🌍\r\n\tконец";
        assertEquals("",store.readText(path));
        long inode=Os.stat(new File(root,path).getPath()).st_ino;
        store.saveText(path,"",text);
        assertNotEquals(inode,Os.stat(new File(root,path).getPath()).st_ino);
        rejected(()->store.saveText(path,"","устарело"));
        rejected(()->store.createFile(path));
        rejected(()->store.createDirectory(path));
        rejected(()->store.delete("мир"));
        assertEquals(text,store.readText(path));
        List<ServerFileStore.Entry> entries=store.list("");
        assertEquals(2,entries.size());assertTrue(entries.get(0).directory);
        assertEquals("мир",entries.get(0).name);
        ServerFileStore.Entry item=store.list("мир").get(0);
        assertEquals(path,item.path);assertFalse(item.directory);
        assertEquals(text.getBytes("UTF-8").length,item.size);
        store.delete(path);store.delete("мир");store.delete("a");
        assertTrue(store.list("").isEmpty());
    }

    @Test public void staleEditAndListingCannotReplaceOrDeleteAnotherObject() throws Exception {
        store.createFile("note");
        ServerFileStore.Entry entry=store.list("").get(0);
        ServerFileStore.EditSnapshot snapshot=store.readSnapshot(entry.path);
        assertEquals("",snapshot.text);
        File note=new File(root,"note");
        // Сохраняем старый inode занятым, чтобы исключить повторное использование номера.
        assertTrue(note.renameTo(new File(root,"old")));
        store.createFile("note");
        rejected(()->store.saveText(snapshot,"changed"));
        rejected(()->store.delete(entry));
        assertEquals("",store.readText("note"));
        assertEquals(2,root.list().length);

        ServerFileStore.EditSnapshot current=store.readSnapshot("note");
        try(FileOutputStream file=new FileOutputStream(note)) { file.write('a'); }
        rejected(()->store.saveText(current,"changed"));
        assertEquals("a",store.readText("note"));
        store.saveText(store.readSnapshot("note"),"b");
        assertEquals("b",store.readText("note"));

        store.createDirectory("dir");
        ServerFileStore.Entry directory=store.list("").get(0);
        assertTrue(directory.directory);
        assertTrue(new File(root,"dir").renameTo(new File(root,"old-dir")));
        store.createDirectory("dir");
        rejected(()->store.delete(directory));
        assertTrue(new File(root,"dir").isDirectory());
        store.delete(store.list("").get(0));
        assertFalse(new File(root,"dir").exists());
    }

    @Test public void reservedPathsDepthLengthAndAbsentRoot() throws Exception {
        for(String name:new String[]{"a.bak","b.new",".mcsa",".mcsa-uuid.part"}) {
            rejected(()->ServerFileStore.child("",name));
            rejected(()->store.createFile(name));
            assertTrue(new File(root,name).mkdir());
            rejected(()->store.createFile(name+"/x"));
            rejected(()->store.list(name));
        }
        assertTrue(store.list("").isEmpty());
        String path="";
        for(int i=0;i<32;i++) path=ServerFileStore.child(path,"x");
        String deepest=path;
        rejected(()->ServerFileStore.child(deepest,"x"));
        char[] chars=new char[253];Arrays.fill(chars,'x');
        String part=new String(chars);
        String parent=part+"/"+part+"/"+part;
        assertEquals(1016,ServerFileStore.child(parent,part+"x").length());
        rejected(()->ServerFileStore.child(parent,part+"xx"));
        rejected(()->ServerFileStore.child(parent,part+"я"));
        assertTrue(root.renameTo(new File(home,"saved")));
        rejected(()->store.list(""));rejected(()->store.createFile("note"));
        assertFalse(root.exists());
    }

    @Test public void rejectTraversalLinksAndPendingRecovery() throws Exception {
        for(String bad:new String[]{"../outside","/tmp/x","a/../x","a//x","a/","./x","a\\x","C:/x","a\0b","\ud800"}) {
            rejected(()->store.createFile(bad));rejected(()->store.list(bad));
        }
        rejected(()->store.delete(""));rejected(()->ServerFileStore.child("","dir/file"));
        File outside=new File(home,"outside");assertTrue(outside.createNewFile());
        Os.symlink(home.getPath(),new File(root,"parent").getPath());
        Os.symlink(outside.getPath(),new File(root,"link").getPath());
        Os.symlink("missing",new File(root,"dangling").getPath());
        List<String> denied=new ArrayList<>(Arrays.asList("parent/outside","link","dangling"));
        try {
            Os.link(outside.getPath(),new File(root,"hard").getPath());
            denied.add("hard");
        } catch(android.system.ErrnoException error) {
            if(error.errno!=android.system.OsConstants.EACCES&&error.errno!=android.system.OsConstants.EPERM
                    &&error.errno!=android.system.OsConstants.EOPNOTSUPP) throw error;
        }
        for(String path:denied) {
            rejected(()->store.readText(path));rejected(()->store.delete(path));
            rejected(()->store.saveText(path,"","bad"));
            rejected(()->store.importFile(path,new ByteArrayInputStream(new byte[]{1})));
            rejected(()->store.exportFile(path,new ByteArrayOutputStream()));
        }
        rejected(()->store.list("parent"));rejected(()->store.createFile("parent/new"));
        assertFalse(new File(home,"new").exists());assertTrue(store.list("").isEmpty());
        assertTrue(outside.isFile());assertEquals(0,outside.length());
        File transaction=new File(home,"import.transaction");assertTrue(transaction.createNewFile());
        rejected(()->store.createFile("x"));assertTrue(transaction.delete());
        assertTrue(root.renameTo(new File(home,"saved")));
        Os.symlink(home.getPath(),root.getPath());
        rejected(()->store.list(""));rejected(()->store.delete("outside"));
        assertTrue(outside.isFile());
    }

    @Test public void binaryAndOversizeRoundTripButNeverEdit() throws Exception {
        byte[] large=new byte[ServerFileStore.MAX_TEXT_BYTES+1];Arrays.fill(large,(byte)'a');
        for(byte[] bytes:new byte[][]{{'x',0,'z'},{(byte)0xc3,40},large}) {
            store.importFile("raw",new ByteArrayInputStream(bytes));
            rejected(()->store.readText("raw"));rejected(()->store.saveText("raw","",""));
            rejected(()->store.importFile("raw",new ByteArrayInputStream(new byte[0])));
            ByteArrayOutputStream out=new ByteArrayOutputStream();
            store.exportFile("raw",out);assertArrayEquals(bytes,out.toByteArray());
            store.delete("raw");
        }
        store.createFile("text");
        char[] chars=new char[ServerFileStore.MAX_TEXT_BYTES/2];Arrays.fill(chars,'я');
        String max=new String(chars);
        store.saveText("text","",max);
        rejected(()->store.saveText("text",max,max+"!"));
        rejected(()->store.saveText("text",max,"\ud800"));
        rejected(()->store.saveText("text",max,"\0"));
        assertEquals(max,store.readText("text"));
    }

    @Test public void reservationCoversStreamAndReleasesOnFailure() throws Exception {
        synchronized(HostState.LOCK) {
            assertTrue(HostState.idle());
            try {
                for(HostState.Phase phase:HostState.Phase.values()) {
                    if(phase==HostState.Phase.STOPPED) continue;
                    HostState.phase=phase;
                    rejected(()->store.createFile("x"));rejected(()->store.list(""));
                }
                HostState.phase=HostState.Phase.STOPPED;HostState.operation="backup";
                rejected(()->store.list(""));assertEquals("backup",HostState.operation);
            } finally { HostState.phase=HostState.Phase.STOPPED;HostState.operation=null; }
        }
        boolean[] entered={false};
        rejected(()->store.importFile("partial",new InputStream() {
            @Override public int read() { throw new AssertionError(); }
            @Override public int read(byte[] b,int off,int len) throws IOException {
                assertFalse(Thread.holdsLock(HostState.LOCK));assertFalse(HostState.idle());
                rejected(()->store.createFile("nested"));
                if(entered[0]) throw new IOException("Обрыв импорта");
                entered[0]=true;b[off]=1;return 1;
            }
        }));
        assertTrue(entered[0]);assertTrue(HostState.idle());assertTrue(store.list("").isEmpty());
    }

    @Test public void swappedParentCannotRedirectPublication() throws Exception {
        store.createDirectory("dir");
        File old=new File(root,"dir"),moved=new File(root,"moved");
        store.importFile("dir/file",new ByteArrayInputStream(new byte[]{42}) {
            boolean swapped;
            @Override public synchronized int read(byte[] b,int off,int len) {
                if(!swapped) {
                    swapped=true;assertTrue(old.renameTo(moved));
                    try { Os.symlink(home.getPath(),old.getPath()); }
                    catch(android.system.ErrnoException e) { throw new AssertionError(e); }
                }
                return super.read(b,off,len);
            }
        });
        assertFalse(new File(home,"file").exists());
        assertEquals("*",store.readText("moved/file"));
    }
    @Test public void importNeverReplacesFileCreatedDuringTransfer() throws Exception {
        File target=new File(root,"conflict");
        rejected(()->store.importFile("conflict",new ByteArrayInputStream(new byte[]{1,2}) {
            boolean created;
            @Override public synchronized int read(byte[] b,int off,int len) {
                if(!created) {
                    created=true;
                    try(FileOutputStream file=new FileOutputStream(target)) { file.write(42); }
                    catch(IOException error) { throw new AssertionError(error); }
                }
                return super.read(b,off,len);
            }
        }));
        assertEquals("*",store.readText("conflict"));
    }
}
