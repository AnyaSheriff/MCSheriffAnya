package ru.sheriffanya.mcsa;

import android.graphics.Bitmap;
import android.os.SystemClock;
import android.system.ErrnoException;
import android.system.Os;
import android.system.OsConstants;
import android.view.View;
import android.view.ViewGroup;
import android.widget.Button;
import android.widget.TextView;
import androidx.test.core.app.ActivityScenario;
import androidx.test.platform.app.InstrumentationRegistry;
import androidx.test.uiautomator.By;
import androidx.test.uiautomator.BySelector;
import androidx.test.uiautomator.UiDevice;
import androidx.test.uiautomator.UiObject2;
import androidx.test.uiautomator.Until;
import java.io.File;
import java.io.FileOutputStream;
import java.util.UUID;
import java.util.zip.ZipOutputStream;
import org.junit.Test;
import static org.junit.Assert.*;
import static org.junit.Assume.assumeTrue;

/** Только для изолированного тестового приложения. Ядро и службы не запускаем. */
public class ServerFileUiTest {
    private static final long TIMEOUT=15000;
    private final UiDevice device=UiDevice.getInstance(InstrumentationRegistry.getInstrumentation());

    // Только новый эмулятор CI, до запуска ядра и только с тестовыми данными.
    private void shot(String name) throws Exception {
        if(android.os.Build.VERSION.SDK_INT!=36 || !"true".equals(
                InstrumentationRegistry.getArguments().getString("mcsaUiShots"))) return;
        android.app.Instrumentation runner=InstrumentationRegistry.getInstrumentation();
        android.content.Context app=runner.getTargetContext();
        runner.waitForIdleSync();
        device.waitForIdle();
        assertEquals(app.getPackageName(),device.getCurrentPackageName());
        Bitmap image=runner.getUiAutomation().takeScreenshot();
        assertNotNull(image);
        try(FileOutputStream stream=new FileOutputStream(new File(app.getCacheDir(),"mcsa-"+name+".png"))) {
            assertTrue(image.compress(Bitmap.CompressFormat.PNG,100,stream));
        } finally { image.recycle(); }
    }

    // У MainActivity фиксированные пути: тест разрешён только в новом пустом приложении.
    private static final class Fixture implements AutoCloseable {
        private static final String[] DIRS={"config","logs","plugins","world"};
        private static final String[][] FILES={
            {"about.txt","Зелёная долина\nСервер для друзей\nРежим: выживание\nСложность: обычная\n"},
            {"banned-players.json","[]\n"},
            {"motd.txt","Добро пожаловать в Зелёную долину!\n"},
            {"ops.json","[]\n"},
            {"rules.txt","Береги постройки других игроков.\nПомогай новичкам.\n"},
            {"server.properties","motd=Зелёная долина\nmax-players=12\ndifficulty=normal\ngamemode=survival\n"},
            {"whitelist.json","[]\n"}
        };
        final File root;

        Fixture(File home,String name) throws Exception {
            root=new File(home,name);
            boolean present;
            try { Os.lstat(root.getPath());present=true; }
            catch(ErrnoException error) {
                if(error.errno!=OsConstants.ENOENT) throw error;
                present=false;
            }
            if(present) throw new IllegalStateException("Нужен новый изолированный эмулятор; данные не затронуты.");
            Os.mkdir(root.getPath(),0700);
        }

        void populateServer() throws Exception {
            assertEquals("server",root.getName());
            for(String name:DIRS) Os.mkdir(new File(root,name).getPath(),0700);
            for(String[] item:FILES) {
                File file=new File(root,item[0]);
                assertTrue(file.createNewFile());
                try(FileOutputStream out=new FileOutputStream(file)) {
                    out.write(item[1].getBytes(java.nio.charset.StandardCharsets.UTF_8));
                }
            }
        }

        @Override public void close() throws Exception {
            // После закрытия Activity дождаться уже запущенной записи даже при сбое теста.
            if(root.getName().equals("server")) {
                for(Thread thread:Thread.getAllStackTraces().keySet())
                    if("mcsa-files".equals(thread.getName())||"mcsa-write".equals(thread.getName())) thread.join();
            }
            File used=new File(root.getParentFile(),"ui-used-"+UUID.randomUUID());
            Os.rename(root.getPath(),used.getPath());
            // Даже после ошибки удаляем только известные тестовые файлы.
            if(root.getName().equals("server")) {
                new File(used,"notes/test.txt").delete();
                new File(used,"notes").delete();
                for(String[] item:FILES) new File(used,item[0]).delete();
                for(String name:DIRS) new File(used,name).delete();
            } else new File(used,"mcsa-ui.zip").delete();
            assertTrue("Остались тестовые файлы: "+used,used.delete());
        }
    }

    private static View find(View view,String label,boolean button) {
        if(view instanceof TextView && (!button||view instanceof Button)
                && label.contentEquals(((TextView)view).getText())) return view;
        if(view instanceof ViewGroup) {
            ViewGroup group=(ViewGroup)view;
            for(int i=0;i<group.getChildCount();i++) {
                View result=find(group.getChildAt(i),label,button);
                if(result!=null) return result;
            }
        }
        return null;
    }

    // Список заполняется после draw(). Ждём нужный элемент в текущем дереве.
    private View page(ActivityScenario<MainActivity> activity,String label,boolean click) {
        return page(activity,label,click,null);
    }

    private View page(ActivityScenario<MainActivity> activity,String label,boolean click,View previous) {
        long end=SystemClock.elapsedRealtime()+TIMEOUT;
        View[] done={null};
        do {
            activity.onActivity(a->{
                View v=find(a.getWindow().getDecorView(),label,click);
                if(v!=null && v!=previous && v.isShown() && v.isEnabled() && (!click||v.performClick()))
                    done[0]=v;
            });
            if(done[0]!=null) return done[0];
            SystemClock.sleep(50);
        } while(SystemClock.elapsedRealtime()<end);
        throw new AssertionError("Не дождались: "+label);
    }

    private UiObject2 dialog(BySelector selector) {
        UiObject2 object=device.wait(Until.findObject(selector),TIMEOUT);
        assertNotNull("Нет элемента диалога: "+selector,object);
        return object;
    }

    private void answer(boolean accept) {
        // У кнопок MaterialDialog регистр текста зависит от темы.
        BySelector button=By.res("android",accept?"button1":"button2");
        dialog(button).click();
        assertTrue("Диалог не закрылся",device.wait(Until.gone(button),TIMEOUT));
    }

    private void enter(String title,String value) {
        dialog(By.text(title));
        dialog(By.clazz("android.widget.EditText")).setText(value);
        answer(true);
    }

    private void tool(String name) { dialog(By.desc(name)).click(); }
    private void open(String name) { dialog(By.text(name)).click(); }

    private void add(String action) {
        tool("Добавить");
        dialog(By.text("Загрузить файл с телефона"));
        open(action);
    }

    private void delete(String name) {
        tool("Действия: "+name);
        open("Удалить");
    }

    private void sort(String mode,String first,String second) {
        tool("Сортировка");
        dialog(By.text("Сначала новые"));
        dialog(By.text("Сначала большие"));
        open(mode);
        assertTrue(device.wait(Until.gone(By.text("Сначала большие")),TIMEOUT));
        device.waitForIdle();
        assertTrue(dialog(By.text(first)).getVisibleCenter().y < dialog(By.text(second)).getVisibleCenter().y);
    }

    private void explore(ActivityScenario<MainActivity> activity,Fixture server) throws Exception {
        tool("Назад");
        page(activity,"Файлы сервера  ›",false);
        server.populateServer();
        page(activity,"Файлы сервера  ›",true);
        sort("По имени · Я–А","world","plugins");
        sort("По имени","config","logs");
        shot("files");
        tool("Сетка");
        dialog(By.desc("Список"));
        assertEquals(dialog(By.text("config")).getVisibleCenter().y,dialog(By.text("logs")).getVisibleCenter().y);
        shot("grid");
        tool("Действия: about.txt");
        dialog(By.text("Удалить"));
        shot("actions");
        device.pressBack();
        assertTrue(device.wait(Until.gone(By.text("Удалить")),TIMEOUT));
        open("about.txt");
        dialog(By.text("/about.txt"));
        dialog(By.clazz("android.widget.EditText"));
        shot("editor");
        answer(false);
        tool("Список");
        dialog(By.desc("Сетка"));
        tool("Поиск");
        dialog(By.clazz("android.widget.EditText")).setText("orld");
        assertTrue(device.wait(Until.gone(By.text("config")),TIMEOUT));
        dialog(By.text("world"));
        tool("Закрыть поиск");
        open("config");
        page(activity,"Папка пуста.",false);
        open("Сервер");
        dialog(By.text("logs"));
        tool("Назад");
        page(activity,"Файлы сервера  ›",false);
    }

    @Test public void manageFilesWhileStoppedAndConfirmDeletion() throws Exception {
        File home=InstrumentationRegistry.getInstrumentation().getTargetContext().getFilesDir();
        boolean visible;
        long revision;
        synchronized(HostState.LOCK) {
            assumeTrue(HostState.idle());
            visible=HostState.dashboardVisible;
            revision=HostState.revision;
        }
        assumeTrue(!new File(home,"import.transaction").exists());
        try(Fixture server=new Fixture(home,"server");Fixture backups=new Fixture(home,"backups");
                ActivityScenario<MainActivity> activity=ActivityScenario.launch(MainActivity.class)) {
            File folder=new File(server.root,"notes"),file=new File(folder,"test.txt");
            String path="/notes/test.txt",content="Проверка 26.3";
            shot("home");
            activity.onActivity(a->assertTrue(a.findViewById(R.id.tab_settings).performClick()));
            page(activity,"Файлы сервера  ›",false);
            shot("settings");
            page(activity,"Файлы сервера  ›",true);
            page(activity,"Папка пуста.",false);
            add("Создать папку");
            enter("Новая папка",folder.getName());
            dialog(By.desc("Действия: notes"));
            assertTrue(folder.isDirectory());
            open("notes");
            page(activity,"Папка пуста.",false);
            dialog(By.text("notes"));
            add("Создать файл");
            enter("Новый файл",file.getName());
            View beforeSave=page(activity,file.getName(),false);
            open(file.getName());
            assertTrue(file.isFile());
            enter(path,content);
            // Старый список ещё может быть виден до завершения записи.
            page(activity,file.getName(),false,beforeSave);
            assertEquals(content,ServerSettings.read(file));
            tool("Назад");
            dialog(By.desc("Действия: notes"));
            open("notes");
            open(file.getName());
            dialog(By.text(path));
            assertEquals(content,dialog(By.clazz("android.widget.EditText")).getText());
            answer(false);

            delete(file.getName());
            dialog(By.textContains("«"+path+"»"));
            assertTrue(file.exists());
            answer(false);
            assertEquals(content,ServerSettings.read(file));

            // Сервер мог запуститься, пока подтверждение было открыто.
            delete(file.getName());
            dialog(By.textContains("«"+path+"»"));
            synchronized(HostState.LOCK) {
                assertTrue(HostState.idle());
                HostState.phase=HostState.Phase.RUNNING;
            }
            try {
                // У следующего предупреждения тоже есть button1.
                dialog(By.res("android","button1")).click();
                dialog(By.textContains("Останови сервер"));
                answer(true);
                assertEquals(content,ServerSettings.read(file));
            } finally {
                synchronized(HostState.LOCK) { HostState.phase=HostState.Phase.STOPPED; }
            }
            delete(file.getName());
            dialog(By.textContains("«"+path+"»"));
            answer(true);
            page(activity,"Папка пуста.",false);
            assertFalse(file.exists());
            tool("Назад");
            delete(folder.getName());
            dialog(By.textContains("«/notes»"));
            answer(true);
            page(activity,"Папка пуста.",false);
            assertFalse(folder.exists());
            explore(activity,server);

            File copy=new File(backups.root,"mcsa-ui.zip");
            try(ZipOutputStream zip=new ZipOutputStream(new FileOutputStream(copy))) {
                zip.putNextEntry(new java.util.zip.ZipEntry("test.txt"));zip.write(42);zip.closeEntry();
            }
            page(activity,"Резервные копии  ›",true);
            page(activity,copy.getName(),false);
            shot("backups");
            page(activity,"Удалить копию",true);
            dialog(By.textContains("«"+copy.getName()+"»"));
            dialog(By.res("android","button1"));
            answer(false); // Подтверждение запустило бы BackupService.
            assertTrue(copy.isFile());
        } finally {
            synchronized(HostState.LOCK) {
                HostState.dashboardVisible=visible;
                HostState.revision=revision;
            }
        }
    }
}
