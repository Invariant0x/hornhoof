export const messages = {
  en: {
    connect:'Get started', world:'Choose your world', name:'Your company name', types:'Choose a company template', emptyStart:'One orchestrator on the map. You choose the departments as you go.', departments:'Template departments', newCompany:'Create a company',
    signin:'Sign in', invite:'Use an invitation', companyAddress:'Company address', invitationLink:'Invitation link',
    next:'Continue', back:'Back', retry:'Try again', search:'Find a world', empty:'No matching worlds.',
    composition:(departments,products) => `Departments: ${departments} · Products: ${products}`,
    plans:'Connect a model', planIntro:'Connect now or add a model later from your company.',
    personalPlans:'Personal subscriptions', ownModels:'Your models', local_model:'Local model', custom_api:'API key',
    loadingPlans:'Loading connections…', connecting:'Connecting on this machine…', failedPlan:'Connection did not finish. See the terminal and retry.',
    modelHelp:'Run the command on this machine. Enter the API address, model ID and key when prompted. Hornhoof checks one short reply.',
    localHelp:'Start your model server, then run the command on this machine. Enter its address and model ID. A key is optional.',
    reconnectPlan:'Run this command to sign in again. The saved account changes only after the new sign-in succeeds.', runPlan:'Run this command in a terminal on this machine and complete the provider’s sign-in.',
    skip:'Skip for now', managePlans:'Model connections', copy:'Copy command', copied:'Copied', done:'Done', finish:'Create company',
    connected:names => 'Saved connections: ' + names, plansError:'Could not check subscriptions. Retry or skip this step.',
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
    plans:'Подключение модели', planIntro:'Подключи модель сейчас или позже в своей компании.',
    personalPlans:'Личные подписки', ownModels:'Свои модели', local_model:'Локальная модель', custom_api:'Ключ API',
    loadingPlans:'Загружаем подключения…', connecting:'Идет подключение на этой машине…', failedPlan:'Подключение не завершилось. Посмотри сообщение в терминале и попробуй еще раз.',
    modelHelp:'Запусти команду на этой машине. Введи адрес API, название модели и ключ. Hornhoof проверит один короткий ответ.',
    localHelp:'Запусти сервер модели, затем выполни команду на этой машине. Введи адрес и название модели. Если ключ не требуется, нажми Enter.',
    reconnectPlan:'Запусти команду для повторного входа. Сохраненный аккаунт сменится только после успешного входа.', runPlan:'Запусти команду в терминале на этой машине и пройди вход у провайдера.',
    skip:'Пропустить', managePlans:'Подключения моделей', copy:'Скопировать команду', copied:'Скопировано', done:'Готово', finish:'Создать компанию',
    connected:names => 'Сохраненные подключения: ' + names, plansError:'Не удалось проверить подписки. Можно повторить или пропустить этот шаг.',
    setup:'Создание компании', progress:(step,total) => `Шаг ${step} из ${total}`,
    loadError:'Не удалось открыть компанию.', createError:'Не удалось создать компанию. Попробуй еще раз.',
    blank:'Введи название.', invalidAddress:'Введи адрес сервера своей компании.',
    invalidInvite:'Вставь полную ссылку из приглашения в компанию.'
  }
};
