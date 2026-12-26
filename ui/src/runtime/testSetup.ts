import { installGlobals, setDictionary } from './index';

installGlobals();
setDictionary(
  {
    Status: 'Статус',
    Settings: 'Настройки',
    Save: 'Сохранить',
    Dismiss: 'Закрыть',
    'Hello %s': 'Привет %s',
  },
  'ru',
);
