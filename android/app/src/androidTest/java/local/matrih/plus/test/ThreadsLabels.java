package local.matrih.plus.test;

final class ThreadsLabels {
    static final String[] LANGUAGES = {"en","ru","uk","id","zh"};
    private static final String[][] LABELS = {
        {"Create", "Create", "Создать", "Створити", "Buat", "创建"},
        {"More options", "More options", "Другие действия", "Інші дії", "Opsi lainnya", "更多选项"},
        {"For You", "For You", "Для вас", "Для вас", "Untuk Kamu", "推荐"},
        {"Following", "Following", "Подписки", "Підписки", "Mengikuti", "已关注"},
        {"Follow", "Follow", "Подписаться", "Стежити", "Ikuti", "关注"},
        {"Sponsored", "Sponsored", "Реклама", "Реклама", "Bersponsor", "赞助"},
        {"Save", "Save", "Сохранить", "Зберегти", "Simpan", "保存"},
        {"th:Close sheet", "Close sheet", "Закрыть панель", "Закрити панель", "Tutup lembaran", "关闭菜单"},
        {"th:More options", "More options", "Ещё", "Більше", "Opsi lainnya", "更多选项"},
        {"th:Unsave", "Unsave", "Отменить сохранение", "Не зберігати", "Batal simpan", "取消收藏"},
        {"th:Switch accounts", "Switch accounts", "Переключить аккаунты", "Змінити обліковий запис", "Beralih akun", "切换账户"},
        {"Not now", "Not now", "Не сейчас", "Не зараз", "Nanti saja", "暂不"},
        {"What's new?", "What's new?", "What's new?", "What's new?", "What's new?", "What's new?"},
        {"Photo preview", "Photo preview", "Photo preview", "Photo preview", "Photo preview", "Photo preview"},
        {"Threads", "Threads", "Threads", "Threads", "Threads", "Threads"},
        {"th:Add profile", "Add profile", "Добавить профиль", "Додати профіль", "Tambahkan profil", "添加主页"},
        {"th:Log in", "Log in", "Войти", "Увійти", "Login", "登录"},
    };
    static String get(String key, String language) {
        int column = 1;
        for (int i=0; i<LANGUAGES.length; i++) if (LANGUAGES[i].equals(language)) column=i+1;
        for (String[] row:LABELS) if (row[0].equals(key)) return row[column];
        return key;
    }
}
