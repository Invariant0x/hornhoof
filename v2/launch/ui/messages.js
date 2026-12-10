export const messages = {
  en: {
    connect:'Get started', world:'Choose your world', name:'Your company name', types:'Choose a company template', startingScene:'Starting scene', departments:'Template departments', newCompany:'Create a company',
    signin:'Sign in', invite:'Use an invitation', companyAddress:'Company address', invitationLink:'Invitation link',
    next:'Continue', back:'Back', retry:'Try again', search:'Find a world', empty:'No matching worlds.',
    setup:'Company setup', progress:(step,total) => `Step ${step} of ${total}`,
    loadError:'Could not load the company.', createError:'Could not create the company. Try again.',
    blank:'Enter a name.', invalidAddress:'Enter the address of your company server.',
    invalidInvite:'Paste the full invitation link from your company.'
  },
  ru: {
    connect:'Начало работы', world:'Выбери свой мир', name:'Название твоей компании', types:'Выбери шаблон компании', startingScene:'Стартовая сцена', departments:'Отделы шаблона', newCompany:'Создать компанию',
    signin:'Войти', invite:'Войти по приглашению', companyAddress:'Адрес компании', invitationLink:'Ссылка-приглашение',
    next:'Дальше', back:'Назад', retry:'Попробовать снова', search:'Найти мир', empty:'Миры не найдены.',
    setup:'Создание компании', progress:(step,total) => `Шаг ${step} из ${total}`,
    loadError:'Не удалось открыть компанию.', createError:'Не удалось создать компанию. Попробуй еще раз.',
    blank:'Введи название.', invalidAddress:'Введи адрес сервера своей компании.',
    invalidInvite:'Вставь полную ссылку из приглашения в компанию.'
  }
};
