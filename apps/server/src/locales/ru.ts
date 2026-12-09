import type { ServerWords } from './en.js';

export const ru: ServerWords = {
  assignment: 'Назначение',

  refusals: {
    assistant_key_invalid: 'ключ помощника не открывает Hornhoof, потому что он неверный, его заменили или отозвали, или помощник выключен. Новый ключ делается на карточке помощника в разделе Люди.',
    assistant_owner_inactive: 'сейчас вы выключены в Hornhoof, и включить вас может владелец компании.',
    assistant_agent_refused: 'в Hornhoof вы не пишете этому сотруднику.',
    agent_unknown: 'в Hornhoof нет такого сотрудника, или его убрали.',
    agent_not_ready: 'адресат сейчас не может ответить, например пока у него нет плана или машины для работы.',
    orchestrator_not_ready: 'оркестратор сейчас не может ответить.',
    request_unknown: 'в Hornhoof нет такого запроса.',
    request_closed: 'на этот запрос уже ответили.',
    decision_not_allowed: 'в Hornhoof это решение принимаете не вы.',
    task_invalid: 'такой ответ не подходит к запросу.',
    attachment_unknown: 'такого файла в Hornhoof нет, его удалили через 30 дней, или вам его там не открыть.',
    file_empty: 'файл пустой.',
    file_too_big: megabytes => `файл больше ${megabytes} МБ.`,
    file_lost: 'этого файла больше нет в хранилище файлов компании, и его копии не осталось.',
    file_away: 'этот файл хранится на машине компании, которой сейчас нет в сети. Попробуйте еще раз, когда она вернется.',
    file_store_full: 'на машинах компании не осталось для него места, пока не уйдут файлы или какая-то машина не даст файлам больше места.',
    file_store_busy: 'сервер компании держит столько файлов для других ее машин, сколько у него есть места, пока они их не заберут. Попробуйте еще раз чуть позже.',
    file_link_expired: days => `ссылка на файл работала ${days} дней, и они прошли.`,
    attachment_invalid: 'в Hornhoof закончилось место для файлов компании.',
  },

  boot: {
    filesDirMissing: 'FILES_DIR не задан: сервер в работе хранит в нем файлы, а без него они пропали бы при следующем перезапуске. Укажите в FILES_DIR постоянную папку, как compose.yaml указывает /files, и запустите снова.',
  },

  bot: {
    orchestrator: 'Оркестратор',
    unknown: (id, username) =>
      `Я вас пока не знаю. Попросите владельца компании добавить ваш Telegram в вашу строку в разделе «Люди» в Hornhoof. Ваш номер в Telegram: ${id}${username ? `, имя пользователя: ${username}` : ''}.`,
    inactive: 'Сейчас вы не активны в компании в Hornhoof, поэтому я не могу принять сообщение. Спросите об этом владельца компании.',
    notYours: agent => `В Hornhoof вам нельзя писать этому сотруднику (${agent}), поэтому я не могу передать ваше сообщение. Если нужно, спросите владельца компании.`,
    unreadable: 'Такое сообщение я прочитать не могу. Пришлите текст, файл, фото, видео или голосовое.',
    fileLost: name => `Файл ${name} не дошел. Пришлите его, пожалуйста, еще раз чуть позже.`,
    fileTooBig: (name, limit) => `Файл ${name} слишком большой: бот получает из Telegram файлы до ${limit} МБ. Пришлите ссылку или разбейте на части.`,
    bigFile: (name, url, days) => `Файл ${name} больше 50 МБ, столько Telegram не передает. По ссылке его можно скачать ${days} дней: ${url}`,
    noRoom: name => `Файл ${name} не дошел: в Hornhoof закончилось место для файлов компании. Спросите об этом владельца компании.`,
    machineOffline: agent => `Машина, на которой работает ${agent}, сейчас не в сети. Напишите снова, когда она подключится.`,
    notReady: agent => `${agent} сейчас не может ответить. Откройте Hornhoof, чтобы узнать почему, или напишите позже.`,
    failed: 'Ваше сообщение не дошло. Напишите его, пожалуйста, еще раз чуть позже.',
    planLimit: agent => `${agent}: лимит подписки исчерпан. Напишите снова после обновления лимита.`,
    tooMany: agent => `${agent}: слишком много запросов. Напишите снова чуть позже.`,
    toolsUnavailable: agent => `${agent} не смог подключиться к нужным инструментам Hornhoof. Попросите владельца машины проверить подключение.`,
    noAnswer: agent => `${agent}: ответить в этот раз не получилось. Откройте Hornhoof, чтобы узнать почему, или напишите еще раз.`,
  },

  taskKind: { label: 'Вид', bug: 'ошибка', known_behavior: 'известное поведение', unknown_path: 'неизвестный путь', legacy_code: 'старый код' },

  worker: {
    noLeader: 'Эта машина не может связаться с сервером компании. Откройте компанию на машине, где хранятся ее данные:',
    server: 'сервер компании',
    orAt: url => `или по адресу ${url}.`,
    disconnected: 'Эту машину отключили от компании. Чтобы подключить ее снова, возьмите новую команду в Hornhoof в разделе «Машины» и выполните ее здесь.',
  },

  notices: {
    lowDisk: machine => `${machine}: мало места на диске`,
    diskPressure: machine => `${machine}: потолок ходов снижен из-за нагрузки на диск`,
    peerLimit: machine => `${machine}: достигнут предел потоков или сессий HTTP/2`,
    serviceTrouble: (machine, service) => `${machine}: служба ${service} не работает`,
    mergeHoldsPrune: merge => `Слияние (${merge}) не дает очищать историю базы`,
    journalGrown: 'История базы слишком выросла, пока слияния не дают ее очищать',
    oldDatabaseKept: machine => `${machine}: после слияния там остается старая база компании`,
    silentMachine: machine => `${machine}: нет отчета`,
    nodeNotBack: machine => `${machine}: узел не вернулся после обновления`,
    noTakeover: machines => `${machines}: связь слишком медленная, чтобы подхватить сервер`,
    nodeBehind: (machine, version) => `${machine}: узел еще на ${version}, и его никто не обновляет`,
    keptFolders: machine => `${machine}: папки сотрудников с незалитой работой`,
    phoneTrouble: machine => `${machine}: телефоны, которые машина не видит готовыми`,
    marked: { read: 'прочитано', done: 'разобрано' },
    machineNoName: 'машина без имени',
    versionUnknown: 'версии, которую он не называет',
    releaseCi: 'CI выпуска',
    markedCount: (status, count) => `${status}: ${count}`,
    afterTurn: turn => `после хода ${turn}`,
    turn: turn => `ход ${turn}`,
    waitSet: (setter, until) => `поставил ${setter}, до ${until}`,
    queueStill: agent => `${agent}: очередь стоит`,
    runSilent: (_work, run, part) => `Прогон ${run}, часть ${part} молчит`,
    runQueued: (_work, run) => `Прогон ${run} ждет машину`,
    updateWaits: machine => `${machine}: обновление ждёт`,
    updateCalledOff: 'обновление отменено',
  },

  operator: {
    cases: {
      assignment_unrecorded: 'слова поручения не записаны за минуту',
      recorded_no_activity: 'после квитанции нет первого своего события пять минут',
      live_words_not_taken: 'три живые доставки подряд не взяты',
      startup_exit: 'программа завершилась в первую минуту запуска',
      question_waiting: 'вопрос программы ждет ответа тридцать секунд',
      not_started: 'ход закончился до запуска программы',
      node_cannot_work: 'машина не может писать в свою рабочую папку',
    },
    named: (name, reason) => `${name}: ${reason}`,
    wordsOnHold: name => `${name}: слова ждут дольше пяти минут`,
    holdNeedsAttention: name => `${name}: удержание требует внимания`,
    notStarted: name => `${name}: ход закончился до запуска программы`,
  },
};

/* What a node from before refusals had a word of their own wrote as the first line of a refused part's log. The server reads
   old logs for it, so it is kept as the node wrote it, here with the Russian words and not in code. */
export const OLD_NODE_REFUSAL_MARK = 'запусти через run_tests';

export default ru;
