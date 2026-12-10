export const messages = {
  en: {
    connect:'Get started', world:'Choose your world', name:'Your company name', types:'Choose a company template', emptyStart:'One orchestrator on the map. You choose the departments as you go.', departments:'Template departments', newCompany:'Create a company',
    signin:'Sign in', invite:'Use an invitation', companyAddress:'Company address', invitationLink:'Invitation link',
    next:'Continue', back:'Back', retry:'Try again', search:'Find a world', empty:'No matching worlds.',
    composition:(departments,products) => `Departments: ${departments} · Products: ${products}`,
    selected:'Selected', plans:'Add a subscription', planIntro:'Connect a personal AI plan on this machine, or continue and add one later.',
    reconnectPlan:'Run this command to sign in again. The saved account changes only after the new sign-in succeeds.', runPlan:'Run this command in a terminal on this machine and complete the provider’s sign-in.',
    skip:'Skip for now', managePlans:'Subscriptions', copy:'Copy command', copied:'Copied', done:'Done', finish:'Create company',
    connected:names => 'Sign-in saved: ' + names, plansError:'Could not check subscriptions. Retry or skip this step.',
    setup:'Company setup', progress:(step,total) => `Step ${step} of ${total}`,
    loadError:'Could not load the company.', createError:'Could not create the company. Try again.',
    blank:'Enter a name.', invalidAddress:'Enter the address of your company server.',
    invalidInvite:'Paste the full invitation link from your company.'
  },
  ru: {
    connect:'Начало работы', world:'Выбери свой мир', name:'Название твоей компании', types:'Выбери шаблон компании', emptyStart:'На карте один оркестратор. Дальше ты сам выбираешь отделы.', departments:'Отделы шаблона', newCompany:'Создать компанию',
    signin:'Войти', invite:'Войти по приглашению', companyAddress:'Адрес компании', invitationLink:'Ссылка-приглашение',
    next:'Дальше', back:'Назад', retry:'Попробовать снова', search:'Найти мир', empty:'Миры не найдены.',
    composition:(departments,products) => `Отделы: ${departments} · Продукты: ${products}`,
    selected:'Выбрано', plans:'Добавить подписку', planIntro:'Подключи личную подписку на этой машине или продолжи и добавь ее позже.',
    reconnectPlan:'Запусти команду для повторного входа. Сохраненный аккаунт сменится только после успешного входа.', runPlan:'Запусти команду в терминале на этой машине и пройди вход у провайдера.',
    skip:'Пропустить', managePlans:'Подписки', copy:'Скопировать команду', copied:'Скопировано', done:'Готово', finish:'Создать компанию',
    connected:names => 'Вход сохранен: ' + names, plansError:'Не удалось проверить подписки. Можно повторить или пропустить этот шаг.',
    setup:'Создание компании', progress:(step,total) => `Шаг ${step} из ${total}`,
    loadError:'Не удалось открыть компанию.', createError:'Не удалось создать компанию. Попробуй еще раз.',
    blank:'Введи название.', invalidAddress:'Введи адрес сервера своей компании.',
    invalidInvite:'Вставь полную ссылку из приглашения в компанию.'
  }
};
