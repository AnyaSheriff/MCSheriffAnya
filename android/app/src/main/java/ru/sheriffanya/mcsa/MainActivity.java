package ru.sheriffanya.mcsa;

import android.Manifest;
import androidx.appcompat.app.AppCompatActivity;
import androidx.appcompat.app.AppCompatDelegate;
import androidx.appcompat.widget.AppCompatEditText;
import androidx.appcompat.widget.AppCompatSpinner;
import androidx.core.view.WindowInsetsControllerCompat;
import com.google.android.material.button.MaterialButton;
import com.google.android.material.card.MaterialCardView;
import com.google.android.material.color.MaterialColors;
import com.google.android.material.color.DynamicColors;
import com.google.android.material.color.DynamicColorsOptions;
import com.google.android.material.dialog.MaterialAlertDialogBuilder;
import com.google.android.material.materialswitch.MaterialSwitch;
import com.google.android.material.textfield.TextInputLayout;
import android.content.res.Configuration;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.res.ColorStateList;
import android.graphics.Typeface;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.text.InputType;
import android.text.SpannableStringBuilder;
import android.text.Spanned;
import android.text.style.ForegroundColorSpan;
import android.view.View;
import android.view.inputmethod.EditorInfo;
import android.widget.ArrayAdapter;
import android.widget.Button;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.Spinner;
import android.widget.CompoundButton;
import android.widget.TextView;
import com.google.android.material.snackbar.Snackbar;
import java.io.File;
import java.io.IOException;
import java.net.Inet4Address;
import java.net.InetAddress;
import java.net.NetworkInterface;
import java.util.Enumeration;
import java.util.LinkedHashMap;
import java.util.Map;

/** Нативный Material3-интерфейс без WebView и терминала. */
public final class MainActivity extends AppCompatActivity {
    private int INK, GREEN, MUTED, BG, SURFACE, ON_GREEN, CONTAINER, ON_CONTAINER, ERROR, WARNING;
    private final Handler handler=new Handler(Looper.getMainLooper());
    private LinearLayout page, container;
    private int tab;
    private String group;
    private TextView status, log, backupStatus, onlineValue,tpsValue,cpuValue,ramValue,resources;
    private TextView coreStatus,coreSelected,coreDetails,appStatus;
    private Button appCheck,appDownload,appInstall,appCancel;
    private Button coreCheck,coreApply,coreRollback;
    private com.google.android.material.progressindicator.LinearProgressIndicator coreProgress;
    private CoreUpdateStore coreViewStore;
    private final java.util.List<Button> backupButtons=new java.util.ArrayList<>();
    private long shownBackupRevision;
    private String exportName;
    private String filePath="";
    private ServerExplorer explorer;
    // Снимок и черновик могут вместе превысить лимит Bundle. При повороте
    // сохраняем исходный снимок: нельзя подменять его новой версией файла.
    public static final class FileState extends androidx.lifecycle.ViewModel {
        ServerFileStore.EditSnapshot snapshot;
        String draft,transferPath;
        int request;
        long revision;
        androidx.lifecycle.MutableLiveData<String> saving;
    }
    private FileState files;
    private EditText fileInput;
    private androidx.appcompat.app.AlertDialog fileDialog;
    private static final int EXPORT_BACKUP=21,IMPORT_BACKUP=22,IMPORT_SERVER_FILE=23,EXPORT_SERVER_FILE=24;
    private Button start, stop, save, send;
    private ScrollView logScroll;
    private long shownRevision=-1;
    private ServerSettings settings;
    private final Map<String,View> editors=new LinkedHashMap<>();
    private Map<String,String> restoredDraft;
    private final Runnable refresh=new Runnable() {
        @Override public void run() { update(); handler.postDelayed(this,750); }
    };
    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        files=new androidx.lifecycle.ViewModelProvider(this).get(FileState.class);
        // После AppCompat: он уже выбрал светлую/тёмную тему и больше не затрёт палитру.
        // Android DynamicColors docs: later overlays may override the dynamic colors.
        DynamicColors.applyToActivityIfAvailable(this,new DynamicColorsOptions.Builder()
            .setThemeOverlay(com.google.android.material.R.style.ThemeOverlay_Material3_DynamicColors_DayNight)
            .setPrecondition((activity,theme)->new AppPreferences(activity).dynamicColors()).build());
        // На One UI новые system_primary_* могут оставаться голубыми (Material issue #3924).
        // Берём те же выбранные пользователем 65 оттенков, не меняя палитру остальных ОС.
        if(Build.VERSION.SDK_INT>=34&&"samsung".equalsIgnoreCase(Build.MANUFACTURER)
                &&new AppPreferences(this).dynamicColors()) {
            getTheme().applyStyle(R.style.ThemeOverlay_Mcsa_TonalPalette,true);
        }
        INK=color(com.google.android.material.R.attr.colorOnSurface);
        GREEN=color(com.google.android.material.R.attr.colorPrimary);
        MUTED=color(com.google.android.material.R.attr.colorOnSurfaceVariant);
        BG=color(android.R.attr.colorBackground); SURFACE=color(com.google.android.material.R.attr.colorSurface);
        ON_GREEN=color(com.google.android.material.R.attr.colorOnPrimary);
        CONTAINER=color(com.google.android.material.R.attr.colorPrimaryContainer);
        ON_CONTAINER=color(com.google.android.material.R.attr.colorOnPrimaryContainer);
        ERROR=color(com.google.android.material.R.attr.colorError); WARNING=getColor(R.color.warning);
        getWindow().setStatusBarColor(BG); getWindow().setNavigationBarColor(BG);
        boolean light=(getResources().getConfiguration().uiMode&Configuration.UI_MODE_NIGHT_MASK)!=Configuration.UI_MODE_NIGHT_YES;
        WindowInsetsControllerCompat bars=new WindowInsetsControllerCompat(getWindow(),getWindow().getDecorView());
        bars.setAppearanceLightStatusBars(light); bars.setAppearanceLightNavigationBars(light);
        if(state!=null) {
            tab=state.getInt("tab"); group=state.getString("group"); exportName=state.getString("export-name");
            filePath=state.getString("file-path","");
            Bundle draft=state.getBundle("draft");
            if(draft!=null) { restoredDraft=new LinkedHashMap<>(); for(String key:draft.keySet()) restoredDraft.put(key,draft.getString(key)); }
        }
        draw();
        if(files.snapshot!=null) editServerText(files.snapshot);
        if(files.saving!=null) observeWrite(files.saving);
    }
    @Override protected void onDestroy() {
        if(fileDialog!=null) fileDialog.dismiss();
        super.onDestroy();
    }
    @Override protected void onStart() { super.onStart(); synchronized(HostState.LOCK) { HostState.dashboardVisible=tab==0; } handler.post(refresh); }
    @Override protected void onStop() { synchronized(HostState.LOCK) { HostState.dashboardVisible=false; } handler.removeCallbacks(refresh); super.onStop(); }
    @Override protected void onSaveInstanceState(Bundle state) {
        state.putInt("tab",tab); state.putString("group",group); state.putString("export-name",exportName);
        state.putString("file-path",filePath);
        if(fileInput!=null) files.draft=fileInput.getText().toString();
        if(settings!=null && !editors.isEmpty()) {
            Bundle draft=new Bundle(); for(Map.Entry<String,String> e:edited().entrySet()) draft.putString(e.getKey(),e.getValue()); state.putBundle("draft",draft);
        }
        super.onSaveInstanceState(state);
    }
    private int color(int attr) { return MaterialColors.getColor(this,attr,"MCSheriffAnya"); }
    private int dp(int n) { return (int)(n*getResources().getDisplayMetrics().density+0.5f); }
    private TextView text(String value,int size,int color) {
        TextView view=new TextView(this); view.setText(value); view.setTextSize(size); view.setTextColor(color); view.setPadding(0,dp(4),0,dp(4)); return view;
    }
    private Button button(String label,int id,Runnable action) {
        MaterialButton button=new MaterialButton(this); button.setText(label); if(id!=0) button.setId(id); button.setAllCaps(false);
        button.setCornerRadius(dp(12));button.setMinHeight(dp(48));
        button.setStateListAnimator(null);
        tint(button,CONTAINER,ON_CONTAINER);
        button.setOnClickListener(v->action.run()); return button;
    }
    private Button quiet(Button button,int foreground) {
        tint(button,android.graphics.Color.TRANSPARENT,foreground);
        button.setGravity(android.view.Gravity.CENTER_VERTICAL|android.view.Gravity.START);
        button.setPadding(dp(8),dp(8),dp(8),dp(8));return button;
    }
    private void tint(Button button,int background,int foreground) {
        int[][] states=new int[][]{new int[]{-android.R.attr.state_enabled},new int[]{}};
        button.setBackgroundTintList(new ColorStateList(states,new int[]{MaterialColors.layer(SURFACE,INK,0.12f),background}));
        button.setTextColor(new ColorStateList(states,new int[]{MUTED,foreground}));
    }
    private Button navButton(String label,int id,int selected) {
        Button button=button(label,id,()->navigate(selected)); button.setTextSize(13); button.setMinWidth(0); button.setMinimumWidth(0);
        button.setPadding(dp(2),dp(4),dp(2),dp(4)); button.setSingleLine(true);
        tint(button,tab==selected?GREEN:BG,tab==selected?ON_GREEN:GREEN); return button;
    }
    private LinearLayout column() { LinearLayout view=new LinearLayout(this); view.setOrientation(LinearLayout.VERTICAL); return view; }
    private LinearLayout card() {
        LinearLayout view=column(); view.setPadding(dp(16),dp(12),dp(16),dp(12));
        MaterialCardView shell=new MaterialCardView(this); shell.setRadius(dp(16)); shell.setCardBackgroundColor(MaterialColors.layer(SURFACE,INK,0.045f));
        shell.setCardElevation(0); shell.setStrokeWidth(0); shell.addView(view);
        LinearLayout.LayoutParams params=new LinearLayout.LayoutParams(-1,-2); params.setMargins(0,dp(8),0,dp(8)); page.addView(shell,params); return view;
    }
    private void displayPage() {
        LinearLayout root=container;
        setContentView(root);
        // При смене страницы Android не всегда повторяет уже выданные отступы окна.
        root.post(()->{ if(root.isAttachedToWindow()) root.requestApplyInsets(); });
        update();
    }
    private void draw() {
        onlineValue=null;tpsValue=null;cpuValue=null;ramValue=null;resources=null;
        synchronized(HostState.LOCK) { HostState.dashboardVisible=tab==0&&getLifecycle().getCurrentState().isAtLeast(androidx.lifecycle.Lifecycle.State.STARTED); }
        backupStatus=null; backupButtons.clear(); status=null; log=null; start=null; stop=null; save=null; send=null; editors.clear(); settings=null; shownRevision=-1;
        appStatus=null;appCheck=null;appDownload=null;appInstall=null;appCancel=null;coreStatus=null;coreSelected=null;coreDetails=null;coreCheck=null;coreApply=null;coreRollback=null;coreProgress=null;coreViewStore=null;
        explorer=null;
        boolean browsing=tab==2&&"Файлы сервера".equals(group);
        int side=browsing?0:dp(18),top=browsing?0:dp(12),bottom=browsing?0:dp(8);
        container=column(); container.setBackgroundColor(BG); container.setPadding(side,top,side,bottom);
        container.setOnApplyWindowInsetsListener((view,insets)->{
            // В Android15+ target35 рисуется до краёв экрана; элементы остаются за пределами системных панелей.
            view.setPadding(side+insets.getSystemWindowInsetLeft(),top+insets.getSystemWindowInsetTop(),side+insets.getSystemWindowInsetRight(),bottom+insets.getSystemWindowInsetBottom());
            return insets;
        });
        if(browsing) {
            page=container;serverFiles();displayPage();return;
        }
        TextView title=text("MCSheriffAnya",21,INK); title.setTypeface(Typeface.create("sans-serif-medium",Typeface.NORMAL)); container.addView(title);
        if(tab==0) container.addView(text("Minecraft Java 26.3 · Сервер на телефоне",14,MUTED));
        ScrollView scroll=new ScrollView(this); scroll.setFillViewport(true); page=column(); scroll.addView(page); container.addView(scroll,new LinearLayout.LayoutParams(-1,0,1));
        if(tab==0) home(); else if(tab==1) console(); else preferences();
        LinearLayout nav=new LinearLayout(this);
        nav.addView(navButton("Сервер",R.id.tab_home,0),new LinearLayout.LayoutParams(0,-2,1));
        nav.addView(navButton("Консоль",R.id.tab_console,1),new LinearLayout.LayoutParams(0,-2,1));
        nav.addView(navButton("Настройки",R.id.tab_settings,2),new LinearLayout.LayoutParams(0,-2,1));
        container.addView(nav);displayPage();
    }
    private void home() {
        LinearLayout info=card(); status=text("",22,INK); info.addView(status);
        info.addView(text("Termux и Java устанавливать не нужно.",14,MUTED));
        start=button("Запустить сервер",R.id.start_server,this::askStart); tint(start,GREEN,ON_GREEN); info.addView(start);
        stop=button("Сохранить и остановить",R.id.stop_server,()->action(ServerService.STOP,null)); info.addView(stop);
        dashboard();
        LinearLayout address=card(); address.addView(text("Подключение",19,INK));
        try {
            ServerSettings config=new ServerSettings(this,new File(getFilesDir(),"server"));
            String port=config.server.get("server-port","25565");
            address.addView(text("На этом телефоне: 127.0.0.1:"+port,16,INK));
            String ip=lanAddress();
            if(ip!=null) { String value=ip+":"+port; TextView copy=text("В одной Wi-Fi сети: "+value+"\nНажми, чтобы скопировать",16,GREEN); copy.setOnClickListener(v->{ ((ClipboardManager)getSystemService(CLIPBOARD_SERVICE)).setPrimaryClip(ClipData.newPlainText("Сервер",value)); toast("Адрес скопирован"); }); address.addView(copy); }
            else address.addView(text("Подключись к Wi-Fi, чтобы увидеть адрес для других устройств.",14,MUTED));
            String bedrock=config.mcsa.get("bedrock-port","19132");
            address.addView(text((bedrock.equals("0")?"Bedrock выключен.":"Bedrock: UDP "+bedrock+"; поддержка клиента частичная.")+"\nАдрес Wi-Fi не является публичным адресом из интернета.",13,MUTED));
            boolean reports=Boolean.parseBoolean(config.mcsa.get("send-error-reports","true"));
            LinearLayout privacy=card(); privacy.addView(text(reports?"Анонимные отчёты включены":"Анонимные отчёты выключены",16,INK));
            privacy.addView(text("Изменить можно в настройках → Дополнительно.",14,MUTED));
        } catch(IOException error) { address.addView(text(error.getMessage(),14,ERROR)); }
        LinearLayout version=card(); version.addView(text(BuildConfig.RUNTIME_ABI+" · Android 7.0+",14,INK));
        version.addView(text(BuildConfig.RUNTIME_PLUGINS?"WebAssembly-плагины включены.":"В этой сборке WebAssembly-плагины отключены.",14,MUTED));
        version.addView(text("Мир и конфиги сохраняются в данных приложения и переживают обычную остановку и обновление APK с той же подписью.",13,MUTED));
    }
    private TextView metric(LinearLayout row,String label,int id) {
        LinearLayout item=column();item.addView(text(label,12,MUTED));TextView value=text("—",21,INK);value.setId(id);item.addView(value);
        row.addView(item,new LinearLayout.LayoutParams(0,-2,1));return value;
    }
    private void dashboard() {
        LinearLayout stats=card();stats.addView(text("Сейчас на сервере",19,INK));
        LinearLayout first=new LinearLayout(this);onlineValue=metric(first,"Игроки онлайн",R.id.stat_online);tpsValue=metric(first,"TPS / время такта",R.id.stat_tps);stats.addView(first);
        LinearLayout second=new LinearLayout(this);cpuValue=metric(second,"CPU ядра",R.id.stat_cpu);ramValue=metric(second,"RAM ядра",R.id.stat_ram);stats.addView(second);
        resources=text("Показатели появятся после запуска сервера.",12,MUTED);stats.addView(resources);
    }
    private String bytes(long value) { return value<0?"—":android.text.format.Formatter.formatFileSize(this,value); }
    private void updateDashboard(HostState.Phase phase) {
        if(resources==null) return;CoreStatsClient.Snapshot data;
        synchronized(HostState.LOCK) { data=HostState.stats; }
        if(phase!=HostState.Phase.RUNNING||data==null||android.os.SystemClock.elapsedRealtime()-data.at>6500) {
            onlineValue.setText("—");tpsValue.setText("—");cpuValue.setText("—");ramValue.setText("—");
            resources.setText(phase==HostState.Phase.RUNNING?"Ожидаем свежую статистику ядра…":"Показатели появятся после запуска сервера.");return;
        }
        onlineValue.setText(getString(R.string.dashboard_online_format,data.online,data.maxPlayers));
        tpsValue.setText(data.paused?"Пауза":Double.isNaN(data.tps)?"—":String.format(java.util.Locale.getDefault(),"%.1f",data.tps));
        tpsValue.setTextColor(data.paused?MUTED:data.tps<10?ERROR:data.tps<18?WARNING:INK);
        cpuValue.setText(Double.isNaN(data.cpuPercent)?"—":String.format(java.util.Locale.getDefault(),"%.1f%%",data.cpuPercent));ramValue.setText(bytes(data.rssBytes));
        String timing=Double.isNaN(data.mspt)?"—":String.format(java.util.Locale.getDefault(),"%.2f мс",data.mspt);
        resources.setText(getString(R.string.dashboard_resources_format,timing,data.frozen?" · мир заморожен":"",bytes(data.availableRam),bytes(data.totalRam),bytes(data.availableDisk)));
    }
    private void console() {
        page.addView(text("Консоль",23,INK)); page.addView(text("Например: list, tps, say Привет. Команда stop сохранит мир и остановит сервер.",14,MUTED));
        logScroll=new ScrollView(this); log=text("",12,INK); log.setId(R.id.console_log); log.setTypeface(Typeface.MONOSPACE); log.setTextIsSelectable(true); logScroll.addView(log); page.addView(logScroll,new LinearLayout.LayoutParams(-1,dp(360)));
        EditText input=new AppCompatEditText(this); input.setId(R.id.console_input); input.setHint("Команда серверу"); input.setSingleLine(); input.setImeOptions(EditorInfo.IME_ACTION_SEND); page.addView(input);
        Runnable submit=()->{ String value=input.getText().toString(); if(!value.trim().isEmpty()) { action(ServerService.COMMAND,value); input.setText(""); } };
        send=button("Отправить",R.id.console_send,submit); page.addView(send); input.setOnEditorActionListener((v,id,event)->{ if(id==EditorInfo.IME_ACTION_SEND) { submit.run(); return true; } return false; });
    }
    private void preferences() {
        if(group==null) page.addView(text("Настройки",23,INK));
        if("Оформление".equals(group)) { appearance(); return; }
        if("Резервные копии".equals(group)) { backups(); return; }
        if("Обновления".equals(group)) { updates(); return; }
        if("Обновления приложения".equals(group)) { appUpdates(); return; }
        if("Обновления ядра".equals(group)) { coreUpdates(); return; }
        page.addView(text("Настройки сервера применятся при следующем запуске. Оформление можно менять во время игры.",14,MUTED));
        try { settings=new ServerSettings(this,new File(getFilesDir(),"server")); }
        catch(IOException error) { page.addView(text(error.getMessage(),16,ERROR)); return; }
        if(!settings.schemaDiagnostic().isEmpty()) page.addView(text(settings.schemaDiagnostic(),14,WARNING));
        if(group==null) {
            java.util.List<String> groups=new java.util.ArrayList<>();
            java.util.Collections.addAll(groups,"Оформление","Резервные копии","Файлы сервера","Обновления");
            groups.addAll(settings.groups());
            LinearLayout section=card();int index=0;
            for(String name:groups) {
                if(index++==4) { page.addView(text("Параметры сервера",18,INK));section=card(); }
                Button row=quiet(button(name+"  ›",0,()->{ group=name; draw(); }),INK);
                row.setTextSize(16);section.addView(row);
            }
            page.addView(text("Версия игры: 26.3. Комментарии и остальные параметры в конфиге сохраняются.",14,MUTED)); return;
        }
        page.addView(button("‹ Все разделы",0,()->leave(()->{group=null;draw();})));
        page.addView(text(group,20,INK));
        Map<String,String> values=restoredDraft==null?settings.values():restoredDraft; restoredDraft=null;
        for(ServerSettings.Field f:settings.fields()) if(f.group.equals(group)) {
            LinearLayout card=card(); card.addView(text(f.title,17,INK)); card.addView(text(f.help,13,MUTED));
            String value=values.containsKey(f.key)?values.get(f.key):settings.value(f); View editor;
            if(f.toggle()) { MaterialSwitch toggle=new MaterialSwitch(this); toggle.setText("Включено"); toggle.setChecked(Boolean.parseBoolean(value)); editor=toggle; }
            else if(f.choices!=null) {
                Spinner spinner=new AppCompatSpinner(this); spinner.setAdapter(new ArrayAdapter<>(this,android.R.layout.simple_spinner_dropdown_item,f.labels));
                for(int i=0;i<f.choices.length;i++) if(f.choices[i].equals(value)) spinner.setSelection(i); editor=spinner;
            } else {
                EditText input=new AppCompatEditText(this); input.setSingleLine(); input.setText(value);
                if(f.min!=Integer.MIN_VALUE) input.setInputType(InputType.TYPE_CLASS_NUMBER|InputType.TYPE_NUMBER_FLAG_SIGNED); editor=input;
            }
            editor.setTag(f.key); editors.put(f.key,editor);
            if(editor instanceof EditText) {
                TextInputLayout field=new TextInputLayout(this); field.setHint(f.title); field.setBoxBackgroundMode(TextInputLayout.BOX_BACKGROUND_OUTLINE);
                field.addView(editor,new LinearLayout.LayoutParams(-1,-2)); card.addView(field);
            } else card.addView(editor);
        }
        save=button("Сохранить настройки",R.id.save_settings,()->{
            try { settings.save(edited()); draw(); toast("Сохранено. Настройки применятся при следующем запуске."); }
            catch(IOException|IllegalArgumentException error) { alert(error.getMessage()); }
        }); page.addView(save);
    }
    private void appearance() {
        page.addView(button("‹ Все разделы",0,()->{group=null;draw();}));
        page.addView(text("Оформление",20,INK));
        page.addView(text("Применяется сразу. Сервер продолжит работать, а мир и конфиги останутся на месте.",14,MUTED));
        AppPreferences preferences=new AppPreferences(this);
        LinearLayout theme=card(); theme.addView(text("Тема приложения",18,INK));
        String[] values={"system","light","dark"}, labels={"Как в системе","Светлая","Тёмная"};
        int[] ids={R.id.theme_system,R.id.theme_light,R.id.theme_dark};
        for(int i=0;i<values.length;i++) {
            String value=values[i]; Button choice=button(labels[i],ids[i],()->{
                if(value.equals(preferences.theme())) return;
                if(!preferences.saveTheme(value)) { alert("Не удалось сохранить оформление"); return; }
                int mode=AppPreferences.nightMode(value);
                AppCompatDelegate.setDefaultNightMode(mode);
                // Политика может измениться без смены фактической яркости: обновляем выбранную кнопку и в этом случае.
                draw();
            });
            choice.setSelected(value.equals(preferences.theme()));
            choice.setContentDescription(labels[i]+(choice.isSelected()?", выбрана":""));
            if(choice.isSelected()) tint(choice,GREEN,ON_GREEN);
            theme.addView(choice);
        }
        LinearLayout colors=card(); colors.addView(text("Цвета Material You",18,INK));
        boolean available=DynamicColors.isDynamicColorAvailable();
        colors.addView(text(available?"Палитра из обоев и системного оформления телефона.":"На этом устройстве используется палитра приложения. Системные цвета доступны на совместимых устройствах с Android 12 и новее.",14,MUTED));
        MaterialSwitch dynamic=new MaterialSwitch(this); dynamic.setId(R.id.dynamic_colors); dynamic.setText("Использовать системные цвета");
        dynamic.setChecked(preferences.dynamicColors()); dynamic.setEnabled(available);
        dynamic.setOnCheckedChangeListener((v,checked)->{
            if(!preferences.saveDynamicColors(checked)) { dynamic.setOnCheckedChangeListener(null); dynamic.setChecked(!checked); alert("Не удалось сохранить оформление"); return; }
            recreate();
        }); colors.addView(dynamic);
        page.addView(text("Material Design 3 · MCSheriffAnya "+BuildConfig.VERSION_NAME,13,MUTED));
    }
    private void updates() {
        page.addView(button("‹ Все разделы",0,()->{group=null;draw();}));
        page.addView(text("Обновления",20,INK));
        page.addView(button("Ядро сервера  ›",0,()->{group="Обновления ядра";draw();}));
        page.addView(button("Приложение Android  ›",0,()->{group="Обновления приложения";draw();}));
    }
    private void appUpdates() {
        AppUpdateStore.restore(this,()->{if(!isDestroyed()) update();});
        page.addView(button("‹ Обновления",0,()->{group="Обновления";draw();}));
        page.addView(text("Обновления приложения",20,INK));
        page.addView(text("Установлено: "+BuildConfig.VERSION_NAME+". Android попросит подтвердить установку. Мир и настройки сохранятся. Перед установкой останови сервер; важный мир можно заранее экспортировать в разделе резервных копий.",14,MUTED));
        appStatus=text(AppUpdateStore.message,14,MUTED);appStatus.setId(R.id.app_update_status);page.addView(appStatus);
        appCheck=button("Проверить обновления приложения",R.id.app_check_updates,()->AppUpdateStore.check(this,()->{if(!isDestroyed()) update();}));page.addView(appCheck);
        appDownload=button("Скачать приложение",R.id.app_download_update,()->AppUpdateStore.download(this,()->{if(!isDestroyed()) update();}));page.addView(appDownload);
        appInstall=button("Установить приложение",R.id.app_install_update,this::installAppUpdate);page.addView(appInstall);
        appCancel=button("Отменить ожидание установки",R.id.app_cancel_install,()->{AppUpdateStore.Installation pending=AppUpdateStore.currentInstallation();new Thread(()->{AppInstallSession.cancel(getApplicationContext(),pending,"Установка отменена. Можно попробовать снова.");runOnUiThread(()->{if(!isDestroyed()) update();});},"app-install-cancel").start();});page.addView(appCancel);
        updateAppControls();
    }
    private void updateAppControls() {
        if(appStatus==null) return;
        AppUpdateManifest available=AppUpdateStore.available;
        appStatus.setText(AppUpdateStore.message+(available==null?"":"\nВерсия: "+available.version+" · "+android.text.format.Formatter.formatFileSize(this,available.bytes)));
        appCheck.setEnabled(!AppUpdateStore.busy);appDownload.setEnabled(!AppUpdateStore.busy&&available!=null);
        appInstall.setText(AppUpdateStore.readyManifest==null?"Установить приложение":"Установить "+AppUpdateStore.readyManifest.version);
        appInstall.setEnabled(AppUpdateStore.canInstall());
        if(AppUpdateStore.hasInstallation()) { appInstall.setText("Подтвердить установку Android");appInstall.setEnabled(AppInstallSession.hasConfirmation()); }
        appCancel.setVisibility(AppUpdateStore.hasInstallation()?View.VISIBLE:View.GONE);
        if(hasWindowFocus()) showAppConfirmation(true);
    }
    private void installAppUpdate() {
        if(AppUpdateStore.hasInstallation()) { showAppConfirmation(false);return; }
        if(!AppUpdateStore.hasInstallation()&&!HostState.idle()) { alert("Сначала останови сервер и дождись завершения операций.");return; }
        if(Build.VERSION.SDK_INT>=26&&!getPackageManager().canRequestPackageInstalls()) {
            new MaterialAlertDialogBuilder(this).setTitle("Разрешить установку?").setMessage("Откроем настройки Android. Разреши установку из этого приложения, затем вернись и нажми «Установить приложение» ещё раз.")
                .setNegativeButton("Отмена",null).setPositiveButton("Открыть настройки",(d,w)->{
                    try { startActivity(new Intent(android.provider.Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,android.net.Uri.parse("package:"+getPackageName()))); }
                    catch(RuntimeException error) { alert("Открой настройки Android и разреши установку из MCSheriffAnya."); }
                }).show();return;
        }
        final AppUpdateStore.Installation ticket;
        try { ticket=AppUpdateStore.beginInstallation(this); }
        catch(IOException error) { alert(error.getMessage());return; }
        update();
        // APK и операции сервера уже зарезервированы до повторной проверки подписи.
        new Thread(()->{
            try {
                AppUpdateStore.verify(getApplicationContext(),ticket.apk,ticket.manifest);
                AppInstallSession.commit(getApplicationContext(),ticket);
            } catch(Exception error) { AppInstallSession.cancel(getApplicationContext(),ticket,"Проверка или подготовка APK не пройдена. Скачай обновление снова."); }
            runOnUiThread(()->{if(!isDestroyed()) update();});
        },"app-update-verify").start();
    }
    private void showAppConfirmation(boolean onlyUnshown) {
        Intent confirmation=AppInstallSession.confirmation(onlyUnshown);if(confirmation==null) return;
        try { startActivity(confirmation); }
        catch(RuntimeException error) { AppInstallSession.cancel(this,AppUpdateStore.currentInstallation(),"Не удалось открыть установщик Android.");alert("Не удалось открыть установщик Android."); }
    }
    private void coreUpdates() {
        page.addView(button("‹ Все разделы",0,()->{group=null;draw();}));page.addView(text("Обновления ядра",20,INK));
        page.addView(text("Ядро можно обновлять прямо здесь, без переустановки приложения. Перед применением останови сервер; мы сохраним копию мира. Затем запусти сервер снова.",14,MUTED));
        try { coreViewStore=new CoreUpdateStore(this);synchronized(HostState.LOCK) { HostState.coreVersion=coreViewStore.version(); } }
        catch(IOException error) { page.addView(text(error.getMessage(),15,ERROR));return; }
        LinearLayout state=card();coreSelected=text("",17,INK);coreSelected.setId(R.id.core_selected_version);state.addView(coreSelected);
        coreStatus=text("",14,MUTED);coreStatus.setId(R.id.core_update_status);state.addView(coreStatus);
        coreProgress=new com.google.android.material.progressindicator.LinearProgressIndicator(this);coreProgress.setId(R.id.core_update_progress);coreProgress.setMax(100);state.addView(coreProgress,new LinearLayout.LayoutParams(-1,dp(8)));
        coreCheck=button("Проверить обновления",R.id.core_check_updates,()->coreAction(CoreUpdateService.CHECK));state.addView(coreCheck);
        LinearLayout available=card();coreDetails=text("",14,MUTED);available.addView(coreDetails);
        coreApply=button("Скачать и обновить ядро",R.id.core_apply_update,()->{
            CoreManifest manifest;synchronized(HostState.LOCK) { manifest=HostState.coreAvailable; }if(manifest==null) return;
            new MaterialAlertDialogBuilder(this).setTitle("Обновить ядро?").setMessage("Загрузим "+android.text.format.Formatter.formatFileSize(this,manifest.bytes)+", сохраним резервную копию мира и выберем новое ядро. Обновление применится при следующем запуске сервера.")
                .setNegativeButton("Отмена",null).setPositiveButton("Обновить",(d,w)->coreAction(CoreUpdateService.INSTALL)).show();
        });tint(coreApply,GREEN,ON_GREEN);available.addView(coreApply);
        coreRollback=button("Вернуть предыдущее ядро",R.id.core_rollback,()->new MaterialAlertDialogBuilder(this).setTitle("Вернуть предыдущее ядро?")
            .setMessage("Сохраним текущий мир и вернём прежнее ядро. Мир останется в новом формате. Если возвращаешься на r12 или старше, перед запуском восстанови ZIP, созданный до обновления. Изменения после этой копии в неё не войдут.").setNegativeButton("Отмена",null)
            .setPositiveButton("Вернуть",(d,w)->coreAction(CoreUpdateService.ROLLBACK)).show());page.addView(coreRollback);
        page.addView(text(getString(R.string.core_app_version_format,BuildConfig.VERSION_NAME),12,MUTED));
        if(BuildConfig.CORE_HOST_API!=1) page.addView(text("В этой сборке загрузчик ещё не включён.",14,MUTED));
    }
    private void coreAction(String action) {
        try { Intent intent=new Intent(this,CoreUpdateService.class).setAction(action);if(Build.VERSION.SDK_INT>=26) startForegroundService(intent);else startService(intent); }
        catch(RuntimeException error) { alert("Не удалось начать обновление. Попробуй ещё раз."); }
    }
    private void updateCoreControls(HostState.Phase phase,String operation,boolean idle) {
        if(coreStatus==null) return;
        CoreManifest available;String version,message;long downloaded,total;
        synchronized(HostState.LOCK) { available=HostState.coreAvailable;version=HostState.coreVersion;message=HostState.coreUpdateMessage;downloaded=HostState.coreDownloadBytes;total=HostState.coreDownloadTotal; }
        coreSelected.setText(getString(R.string.core_selected_version_format,version));coreStatus.setText(message);
        coreDetails.setText(available==null?"Проверим подпись и подберём файл ядра для твоего устройства.":getString(R.string.core_available_format,available.version,android.text.format.Formatter.formatFileSize(this,available.bytes),available.notes));
        boolean enabled=BuildConfig.CORE_HOST_API==1;
        coreCheck.setEnabled(enabled&&operation==null&&phase!=HostState.Phase.STARTING&&phase!=HostState.Phase.STOPPING);
        coreApply.setEnabled(enabled&&idle&&available!=null);coreRollback.setEnabled(enabled&&idle&&coreViewStore!=null&&coreViewStore.hasPrevious());
        boolean updating=operation!=null&&(operation.startsWith("Обновляем ядро")||operation.startsWith("Проверяем обновления ядра"));
        coreProgress.setVisibility(updating?View.VISIBLE:View.GONE);coreProgress.setIndeterminate(total==0);
        if(total>0) coreProgress.setProgressCompat((int)Math.min(100,downloaded*100/total),true);
    }
    private Button backupButton(String text,int id,Runnable action) {
        Button button=button(text,id,action);backupButtons.add(button);
        if(id==R.id.backup_create) tint(button,GREEN,ON_GREEN);
        if(text.equals("Удалить копию")) quiet(button,ERROR);
        return button;
    }
    private void backups() {
        page.addView(quiet(button("‹ Все разделы",0,()->{group=null;draw();}),GREEN));page.addView(text("Резервные копии",22,INK));
        page.addView(text("Останови сервер для работы с копиями. В ZIP входят мир, настройки, плагины и учётные записи.",14,MUTED));
        synchronized(HostState.LOCK) { shownBackupRevision=HostState.backupRevision;backupStatus=text(HostState.backupMessage,14,GREEN); }
        backupStatus.setId(R.id.backup_status);page.addView(backupStatus);
        page.addView(backupButton("Создать копию",R.id.backup_create,()->backupAction(BackupService.CREATE,null,null)));
        if(Build.VERSION.SDK_INT<28) page.addView(text("Если ZIP открывается как папка, удерживай файл и выбери «Открыть» в верхнем меню.",13,MUTED));
        page.addView(backupButton("Импортировать из памяти",R.id.backup_import,()->{
            Intent pick=new Intent(Intent.ACTION_OPEN_DOCUMENT).setType("application/zip").addCategory(Intent.CATEGORY_OPENABLE);
            pick.putExtra(Intent.EXTRA_MIME_TYPES,new String[]{"application/zip","application/x-zip-compressed","application/octet-stream"});
            try { startActivityForResult(pick,IMPORT_BACKUP); } catch(RuntimeException error) { alert("Не удалось открыть выбор файла: "+error.getMessage()); }
        }));
        try {
            java.util.List<File> copies=new BackupStore(getFilesDir()).list();
            if(copies.isEmpty()) page.addView(text("Копий пока нет. Сохрани настройки или запусти и штатно останови сервер, затем создай первую копию.",14,MUTED));
            for(File copy:copies) {
                LinearLayout item=card();item.addView(text(copy.getName(),14,INK));item.addView(text(android.text.format.Formatter.formatFileSize(this,copy.length()),13,MUTED));
                item.addView(backupButton("Сохранить в память телефона",0,()->{
                    exportName=copy.getName();Intent pick=new Intent(Intent.ACTION_CREATE_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("application/zip").putExtra(Intent.EXTRA_TITLE,exportName);
                    try { startActivityForResult(pick,EXPORT_BACKUP); } catch(RuntimeException error) { alert("Не удалось выбрать место сохранения: "+error.getMessage()); }
                }));
                item.addView(backupButton("Восстановить эту копию",0,()->confirmRestore(()->backupAction(BackupService.RESTORE,copy.getName(),null))));
                item.addView(backupButton("Удалить копию",0,()->confirmDeleteBackup(copy.getName())));
            }
        } catch(IOException error) { page.addView(text(error.getMessage(),14,ERROR)); }
        page.addView(text("Внутренние копии удалятся вместе с приложением. Кнопка сохранения в память создаёт отдельный ZIP вне приложения. Поддерживаются ZIP-копии MCSheriffAnya для 26.3.",13,MUTED));
    }
    private void confirmRestore(Runnable restore) {
        new MaterialAlertDialogBuilder(this).setTitle("Восстановить данные сервера?")
            .setMessage("Текущий мир и настройки будут заменены данными из выбранной копии. Перед заменой приложение сохранит прежние данные отдельной копией.")
            .setNegativeButton("Отмена",null).setPositiveButton("Восстановить",(d,w)->restore.run()).show();
    }
    private void confirmDeleteBackup(String name) {
        try {
            BackupStore.BackupIdentity identity=new BackupStore(getFilesDir()).backupIdentity(name);
            new MaterialAlertDialogBuilder(this).setTitle("Удалить резервную копию?")
                .setMessage("Будет удалена внутренняя копия «"+name+"». Отменить удаление нельзя. Экспортированные ZIP в памяти телефона не затрагиваются.")
                .setNegativeButton("Отмена",null).setPositiveButton("Удалить",(dialog,which)->{
                    if(!HostState.idle()) { alert("Останови сервер и дождись окончания текущей операции.");return; }
                    Intent intent=new Intent(this,BackupService.class).setAction(BackupService.DELETE).putExtra("name",identity.name)
                        .putExtra("device",identity.device).putExtra("inode",identity.inode).putExtra("size",identity.size).putExtra("modified",identity.modified);
                    try { if(Build.VERSION.SDK_INT>=26) startForegroundService(intent);else startService(intent); }
                    catch(RuntimeException error) { alert("Не удалось удалить копию: "+error.getMessage()); }
                }).show();
        } catch(IOException error) { alert(error.getMessage()); }
    }
    private interface FileTask<T> { T run(ServerFileStore store) throws Exception; }
    private <T> void fileTask(FileTask<T> task,java.util.function.Consumer<T> success) {
        LinearLayout origin=page;
        new Thread(()->{
            try {
                T result=task.run(new ServerFileStore(getFilesDir()));
                handler.post(()->{ if(!isFinishing()&&!isDestroyed()&&page==origin) success.accept(result); });
            } catch(Exception error) {
                handler.post(()->{
                    if(isFinishing()||isDestroyed()||page!=origin) return;
                    if(explorer!=null&&!explorer.loaded()) explorer.status(error.getMessage(),true);
                    else alert("Операция с файлом не завершена: "+error.getMessage());
                });
            }
        },"mcsa-files").start();
    }
    private void fileChanged() {
        if("Файлы сервера".equals(group)) draw();
        else toast("Готово");
    }
    private void folder(String path) { filePath=path;draw(); }
    private void explorerBack() {
        if(explorer.closeSearch()) return;
        if(filePath.isEmpty()) { group=null;draw();return; }
        int split=filePath.lastIndexOf('/');folder(split<0?"":filePath.substring(0,split));
    }
    private void serverFiles() {
        String path=filePath;
        explorer=new ServerExplorer(this,path,INK,MUTED,GREEN,ON_GREEN,BG,this::explorerBack,this::folder,
            this::openEntry,this::entryMenu,this::addMenu,()->createEntry(2),this::draw);
        page.addView(explorer,new LinearLayout.LayoutParams(-1,-1));
        if(files.request!=0||files.saving!=null) { explorer.status("Работа с файлом…",false);return; }
        fileTask(s->s.list(path),explorer::show);
    }
    private void addMenu() {
        new MaterialAlertDialogBuilder(this).setTitle("Добавить")
            .setItems(new String[]{"Создать папку","Создать файл","Загрузить файл с телефона"},(d,i)->createEntry(i))
            .setNegativeButton("Отмена",null).show();
    }
    private void createEntry(int kind) {
        String path=filePath;
        askFileName(kind==0?"Новая папка":kind==1?"Новый файл":"Имя файла на сервере",name->{
            try {
                String target=ServerFileStore.child(path,name);
                if(kind==2) {
                    Intent pick=new Intent(Intent.ACTION_OPEN_DOCUMENT).setType("*/*").addCategory(Intent.CATEGORY_OPENABLE);
                    pickFile(pick,IMPORT_SERVER_FILE,target);
                } else fileTask(s->{ if(kind==0) s.createDirectory(target);else s.createFile(target);return null; },v->fileChanged());
            } catch(IOException error) { alert(error.getMessage()); }
        });
    }
    private void openEntry(ServerFileStore.Entry entry) {
        if(entry.directory) folder(entry.path);
        else fileTask(s->s.readSnapshot(entry.path),this::editServerText);
    }
    private void entryMenu(ServerFileStore.Entry entry) {
        String[] options=entry.directory?new String[]{"Открыть","Свойства","Удалить"}:
            new String[]{"Открыть текст","Сохранить на телефон","Свойства","Удалить"};
        new MaterialAlertDialogBuilder(this).setTitle(entry.name).setItems(options,(dialog,i)->{
            if(i==0) openEntry(entry);
            else if(i==options.length-1) confirmDelete(entry);
            else if(i==options.length-2) {
                String date=java.text.DateFormat.getDateTimeInstance().format(new java.util.Date(entry.modified*1000L));
                new MaterialAlertDialogBuilder(this).setTitle("Свойства").setMessage("/"+entry.path+"\n\n"+
                    (entry.directory?"Папка":"Размер: "+bytes(entry.size))+"\nИзменено: "+date)
                    .setPositiveButton("Закрыть",null).show();
            } else {
                Intent pick=new Intent(Intent.ACTION_CREATE_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE)
                    .setType("application/octet-stream").putExtra(Intent.EXTRA_TITLE,entry.name);
                pickFile(pick,EXPORT_SERVER_FILE,entry.path);
            }
        }).setNegativeButton("Отмена",null).show();
    }
    private void confirmDelete(ServerFileStore.Entry entry) {
        new MaterialAlertDialogBuilder(this).setTitle("Удалить?")
            .setMessage("Удалить «/"+entry.path+"»? Это нельзя отменить."+(entry.directory?" Папку можно удалить только если она пуста.":""))
            .setNegativeButton("Отмена",null).setPositiveButton("Удалить",(dialog,which)->
                fileTask(s->{s.delete(entry);return null;},ignored->fileChanged())).show();
    }
    private void askFileName(String title,java.util.function.Consumer<String> action) {
        EditText input=new AppCompatEditText(this);input.setSingleLine();input.setHint("Имя");
        new MaterialAlertDialogBuilder(this).setTitle(title).setView(input).setNegativeButton("Отмена",null)
            .setPositiveButton("Продолжить",(dialog,which)->action.accept(input.getText().toString())).show();
    }
    private void editServerText(ServerFileStore.EditSnapshot snapshot) {
        if(fileDialog!=null||files.request!=0||(files.saving!=null&&files.snapshot==null)) return;
        files.snapshot=snapshot;
        fileInput=new AppCompatEditText(this);fileInput.setText(files.draft==null?snapshot.text:files.draft);
        fileInput.setGravity(android.view.Gravity.TOP);fileInput.setMinLines(8);fileInput.setMaxLines(18);
        fileInput.setTypeface(Typeface.MONOSPACE);fileInput.setTextSize(15);
        fileInput.setInputType(android.text.InputType.TYPE_CLASS_TEXT|android.text.InputType.TYPE_TEXT_FLAG_MULTI_LINE|android.text.InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
        LinearLayout inset=column();inset.setPadding(dp(24),dp(8),dp(24),0);inset.addView(fileInput);
        fileDialog=new MaterialAlertDialogBuilder(this).setTitle("/"+snapshot.path).setView(inset).setCancelable(false)
            .setNegativeButton("Отмена",null).setPositiveButton("Сохранить",null).show();
        fileDialog.getButton(-2).setOnClickListener(v->{
            if(snapshot.text.contentEquals(fileInput.getText())) closeEditor();
            else new MaterialAlertDialogBuilder(this).setTitle("Отменить изменения?").setNegativeButton("Остаться",null)
                .setPositiveButton("Не сохранять",(d,w)->closeEditor()).show();
        });
        fileDialog.getButton(-1).setOnClickListener(v->{
            String changed=fileInput.getText().toString();
            files.draft=changed;
            writeFile(s->{s.saveText(snapshot,changed);return null;});
        });
        enableEditor(files.saving==null);
    }
    private void enableEditor(boolean enabled) {
        fileInput.setEnabled(enabled);
        fileDialog.getButton(-1).setEnabled(enabled);fileDialog.getButton(-2).setEnabled(enabled);
    }
    private void closeEditor() {
        fileDialog.dismiss();fileDialog=null;fileInput=null;files.snapshot=null;files.draft=null;
    }
    private void writeFile(FileTask<Void> task) {
        if(files.saving!=null) return;
        if(fileDialog!=null) enableEditor(false);
        androidx.lifecycle.MutableLiveData<String> result=new androidx.lifecycle.MutableLiveData<>();
        files.saving=result;observeWrite(result);
        if(fileDialog==null) draw();
        new Thread(()->{
            try { task.run(new ServerFileStore(getFilesDir()));result.postValue(""); }
            catch(Exception error) { result.postValue("Операция с файлом не завершена: "+error.getMessage()); }
        },"mcsa-write").start();
    }
    private void observeWrite(androidx.lifecycle.MutableLiveData<String> result) {
        result.observe(this,error->{
            if(files.saving!=result) return;
            files.saving=null;result.removeObservers(this);
            if(fileDialog!=null) {
                if(error.isEmpty()) closeEditor();else enableEditor(true);
            }
            if("Файлы сервера".equals(group)) draw();
            if(error.isEmpty()) toast("Готово");else alert(error);
        });
    }
    private void pickFile(Intent pick,int request,String target) {
        if(files.request!=0||files.saving!=null) return;
        synchronized(HostState.LOCK) {
            if(!HostState.idle()) { alert("Дождись завершения текущей операции.");return; }
            files.revision=HostState.revision;
        }
        files.request=request;files.transferPath=target;
        try { startActivityForResult(pick,request); }
        catch(RuntimeException error) { files.request=0;files.transferPath=null;alert("Не удалось выбрать файл: "+error.getMessage()); }
    }
    private java.io.OutputStream emptyDocument(android.net.Uri uri) throws IOException {
        // «wt» обнуляет документ ещё до проверки источника. Разрешаем только пустой документ.
        android.os.ParcelFileDescriptor fd=getContentResolver().openFileDescriptor(uri,"rw");
        if(fd==null) throw new IOException("Выбранный файл недоступен.");
        if(fd.getStatSize()!=0) { fd.close();throw new IOException("Выбери новый пустой файл на телефоне."); }
        return new android.os.ParcelFileDescriptor.AutoCloseOutputStream(fd);
    }
    @Override protected void onActivityResult(int request,int result,Intent data) {
        super.onActivityResult(request,result,data);
        if(request==IMPORT_SERVER_FILE||request==EXPORT_SERVER_FILE) {
            if(request!=files.request) return;
            String target=files.transferPath;files.transferPath=null;files.request=0;
            android.net.Uri document=data==null?null:data.getData();
            if(result!=RESULT_OK) { draw();return; }
            boolean current;
            synchronized(HostState.LOCK) { current=HostState.idle()&&files.revision==HostState.revision; }
            if(!current||!"Файлы сервера".equals(group)||document==null||!"content".equals(document.getScheme())
                    ||document.getAuthority()==null||document.getAuthority().isEmpty()) {
                draw();alert("Операция отменена. Выбери файл заново.");return;
            }
            long revision=files.revision;
            writeFile(s->{
                if(request==IMPORT_SERVER_FILE) {
                    try(java.io.InputStream in=getContentResolver().openInputStream(document)) {
                        if(in==null) throw new IOException("Выбранный файл недоступен.");
                        synchronized(HostState.LOCK) {
                            if(HostState.revision!=revision) throw new IOException("Выбери папку заново.");
                        }
                        s.importFile(target,in);
                    }
                } else s.exportFile(target,()->{
                    // ServerFileStore.access уже занял сервер и увеличил счётчик на один.
                    synchronized(HostState.LOCK) {
                        if(HostState.revision!=revision+1) throw new IOException("Выбери файл заново.");
                    }
                    return emptyDocument(document);
                });
                return null;
            });
            return;
        }
        if(result!=RESULT_OK||data==null||data.getData()==null) return;
        android.net.Uri uri=data.getData();
        if(request==EXPORT_BACKUP&&exportName!=null) backupAction(BackupService.EXPORT,exportName,uri);
        else if(request==IMPORT_BACKUP) confirmRestore(()->backupAction(BackupService.IMPORT,null,uri));
    }
    private void backupAction(String action,String name,android.net.Uri uri) {
        if(!HostState.idle()) { alert("Останови сервер и дождись окончания текущей операции с копией.");return; }
        Intent intent=new Intent(this,BackupService.class).setAction(action);
        if(name!=null) intent.putExtra("name",name);
        if(uri!=null) intent.setData(uri).addFlags(BackupService.IMPORT.equals(action)?Intent.FLAG_GRANT_READ_URI_PERMISSION:Intent.FLAG_GRANT_WRITE_URI_PERMISSION);
        try { if(Build.VERSION.SDK_INT>=26) startForegroundService(intent);else startService(intent); }
        catch(RuntimeException error) { alert("Не удалось начать работу с копией: "+error.getMessage()); }
    }
    private Map<String,String> edited() {
        Map<String,String> values=settings.values();
        for(ServerSettings.Field f:settings.fields()) {
            View v=editors.get(f.key); if(v==null) continue;
            if(v instanceof CompoundButton) values.put(f.key,Boolean.toString(((CompoundButton)v).isChecked()));
            else if(v instanceof Spinner) values.put(f.key,f.choices[((Spinner)v).getSelectedItemPosition()]);
            else values.put(f.key,((EditText)v).getText().toString());
        }
        return values;
    }
    private void leave(Runnable next) {
        if(settings!=null && !editors.isEmpty() && !edited().equals(settings.values())) {
            new MaterialAlertDialogBuilder(this).setTitle("Есть несохранённые изменения").setMessage("Остаться в настройках или выйти без сохранения?")
                .setNegativeButton("Остаться",null).setPositiveButton("Не сохранять",(d,w)->next.run()).show();
        } else next.run();
    }
    private void navigate(int next) { leave(()->{ tab=next; group=null; restoredDraft=null; draw(); }); }
    @Override public void onBackPressed() { if(explorer!=null) explorerBack();else if(tab==2 && group!=null) leave(()->{group=null;draw();}); else leave(super::onBackPressed); }
    private void askStart() {
        if(!HostState.idle()) return;
        if(Build.VERSION.SDK_INT>=33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS)!=PackageManager.PERMISSION_GRANTED)
            requestPermissions(new String[]{Manifest.permission.POST_NOTIFICATIONS},10);
        else launch();
    }
    @Override public void onRequestPermissionsResult(int request,String[] permissions,int[] grants) { super.onRequestPermissionsResult(request,permissions,grants); if(request==10) launch(); }
    private void launch() {
        try { Intent intent=new Intent(this,ServerService.class).setAction(ServerService.START); if(Build.VERSION.SDK_INT>=26) startForegroundService(intent); else startService(intent); }
        catch(RuntimeException error) { alert("Не удалось запустить сервер: "+error.getMessage()); }
    }
    private void action(String action,String value) { Intent intent=new Intent(this,ServerService.class).setAction(action); if(value!=null) intent.putExtra("command",value); startService(intent); }
    private void update() {
        if(AppUpdateStore.canReconcileInstallation()) AppInstallSession.reconcile(this);
        HostState.Phase phase; String message; long revision;
        synchronized(HostState.LOCK) { phase=HostState.phase;message=HostState.message;revision=HostState.revision; }
        String operation,backupMessage;long backupRevision;
        synchronized(HostState.LOCK) { operation=HostState.operation;backupMessage=HostState.backupMessage;backupRevision=HostState.backupRevision; }
        updateDashboard(phase);
        boolean idle=phase==HostState.Phase.STOPPED&&operation==null;
        updateCoreControls(phase,operation,idle);
        updateAppControls();
        if(backupStatus!=null) {
            if(operation==null&&shownBackupRevision!=backupRevision) { draw();return; }
            backupStatus.setText(operation==null?backupMessage:operation);
        }
        for(Button button:backupButtons) button.setEnabled(idle);
        if(status!=null) status.setText(operation==null?message:operation);
        if(start!=null) start.setEnabled(idle);
        if(stop!=null) stop.setEnabled(phase!=HostState.Phase.STOPPED && phase!=HostState.Phase.STOPPING);
        if(save!=null) save.setEnabled(idle);
        if(send!=null) send.setEnabled(phase==HostState.Phase.RUNNING);
        for(Map.Entry<String,View> e:editors.entrySet()) e.getValue().setEnabled(idle && (!e.getKey().equals("level-seed") || !new File(getFilesDir(),"server/world").exists()));
        if(log!=null && shownRevision!=revision) {
            boolean bottom=logScroll.getScrollY()+logScroll.getHeight()>=log.getHeight()-dp(24);
            String value=HostState.logs(); SpannableStringBuilder styled=new SpannableStringBuilder(value); int offset=0;
            for(String line:value.split("\n",-1)) {
                int color=line.contains("/ERROR]")?ERROR:line.contains("/WARN]")?WARNING:line.startsWith("› ")?GREEN:INK;
                if(!line.isEmpty()) styled.setSpan(new ForegroundColorSpan(color),offset,offset+line.length(),Spanned.SPAN_EXCLUSIVE_EXCLUSIVE); offset+=line.length()+1;
            }
            log.setText(styled); shownRevision=revision; if(bottom) logScroll.post(()->logScroll.fullScroll(View.FOCUS_DOWN));
        }
    }
    private String lanAddress() {
        try {
            Enumeration<NetworkInterface> interfaces=NetworkInterface.getNetworkInterfaces();
            while(interfaces.hasMoreElements()) { NetworkInterface network=interfaces.nextElement(); if(!network.isUp()||network.isLoopback()) continue;
                Enumeration<InetAddress> addresses=network.getInetAddresses(); while(addresses.hasMoreElements()) { InetAddress address=addresses.nextElement(); if(address instanceof Inet4Address && address.isSiteLocalAddress()) return address.getHostAddress(); }
            }
        } catch(Exception ignored) { }
        return null;
    }
    private void toast(String text) {
        Snackbar bar=Snackbar.make(container,text,Snackbar.LENGTH_SHORT);
        if(explorer==null) bar.setAnchorView(container.getChildAt(container.getChildCount()-1));
        else bar.setAnchorView(explorer.actionBar());
        bar.show();
    }
    private void alert(String text) { new MaterialAlertDialogBuilder(this).setMessage(text).setPositiveButton("Понятно",null).show(); }
}
