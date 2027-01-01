import type { SettingsFieldSpec } from './types';

export const NAVIGATION_SCHEMA: readonly SettingsFieldSpec[] = [
  {
    uciKey: '_ui_quick_controls_widget',
    type: 'custom',
    labelRu: 'Внешний вид и навигация',
    labelEn: 'Appearance & Navigation',
    descRu:
      'Мгновенное переключение режима интерфейса, расположения меню и верхней панели управления.',
    descEn:
      'Instantly switch interface mode, navigation bar position, and top toolbar layout.',
  },
  {
    uciKey: 'router_name',
    type: 'text',
    labelRu: 'Название роутера',
    labelEn: 'Router Name',
    descRu:
      'Своё название роутера, отображаемое в заголовке вкладки браузера и рядом с надписью Tachyon в верхнем меню.',
    descEn:
      'Custom router name displayed in the browser tab title and next to Tachyon in the navigation header.',
    placeholderRu: 'Домашний роутер / Офис / Дача',
    placeholderEn: 'Home Router / Office / Dacha',
  },
  {
    uciKey: '_ui_theme_widget',
    type: 'custom',
    labelRu: 'Цветовая тема интерфейса',
    labelEn: 'Interface Color Theme',
    descRu:
      'Выбор одной из 19 готовых тем оформления или создание собственной палитры с импортом JSON.',
    descEn:
      'Choose one of 19 built-in themes or build your own palette with JSON import.',
  },
  {
    uciKey: '_panel_auth_widget',
    type: 'custom',
    labelRu: 'Авторизация и пароль панели',
    labelEn: 'Panel Login & Password',
    descRu:
      'Настройка входа в панель Tachyon: учётные данные роутера (LuCI) по умолчанию или отдельный логин и пароль.',
    descEn:
      'Configure Tachyon panel login: router (LuCI) credentials by default or a separate username and password.',
  },
  {
    uciKey: '_dashboard_layout_widget',
    type: 'custom',
    labelRu: 'Виджеты и пресеты дашборда',
    labelEn: 'Dashboard Widgets & Presets',
    descRu:
      'Выберите один из 5 готовых пресетов дашборда или настройте вид отображения, ширину (100% / 50%), видимость и расположение каждого виджета на 2-колоночном макете.',
    descEn:
      'Select one of 5 dashboard presets or customize the display view, width (100% / 50%), visibility, and placement of every widget on the 2-column layout.',
  },
  {
    uciKey: 'default_tab',
    type: 'select',
    labelRu: 'Вкладка по умолчанию при входе',
    labelEn: 'Default Tab on Startup',
    descRu: 'Выберите, какая вкладка открывается автоматически при входе в Tachyon.',
    descEn: 'Select which tab opens automatically when entering Tachyon.',
    defaultValue: 'dashboard',
    options: [
      { value: 'dashboard', labelRu: 'Дашборд', labelEn: 'Dashboard' },
      { value: 'section', labelRu: 'Секции', labelEn: 'Sections' },
      /* @tachyon-full-only:start */
      { value: 'server', labelRu: 'Серверы', labelEn: 'Servers' },
      { value: 'profile', labelRu: 'Семейные профили', labelEn: 'Family Profiles' },
      { value: 'schedule', labelRu: 'Родительский контроль', labelEn: 'Parental Control' },
      { value: 'guest_mode', labelRu: 'Гостевой режим', labelEn: 'Guest Mode' },
      /* @tachyon-full-only:end */
      { value: 'local_devices', labelRu: 'Устройства LAN', labelEn: 'LAN Devices' },
      { value: 'monitoring', labelRu: 'Мониторинг', labelEn: 'Monitoring' },
      { value: 'diagnostic', labelRu: 'Диагностика', labelEn: 'Diagnostics' },
      { value: 'updates', labelRu: 'Компоненты', labelEn: 'Components' },
      { value: 'settings', labelRu: 'Настройки', labelEn: 'Settings' },
      /* @tachyon-full-only:start */
      { value: 'telegram', labelRu: 'Телеграм-бот', labelEn: 'Telegram Bot' },
      /* @tachyon-full-only:end */
    ],
  },
  {
    uciKey: '_tabs_order_widget',
    type: 'custom',
    labelRu: 'Порядок и видимость вкладок меню',
    labelEn: 'Tab Order & Visibility',
    descRu:
      'Настройте порядок и видимость вкладок главного меню. Используйте стрелки для перемещения и переключатели для показа/скрытия.',
    descEn:
      'Customize the order and visibility of tabs in the main navigation menu. Use the arrows to reorder and checkboxes to show or hide tabs.',
  },
  {
    uciKey: '_components_visibility_widget',
    type: 'custom',
    labelRu: 'Видимость карточек компонентов',
    labelEn: 'Component Cards Visibility',
    descRu:
      'Настройте, какие карточки компонентов отображаются во вкладке «Компоненты».',
    descEn:
      'Customize which component cards are displayed in the Components tab. Checkboxes show or hide components.',
  },
];
