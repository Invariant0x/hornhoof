import { needMaterials, tr } from "./labels";
import rules from "../../contract/rules.json";
import {
  Armchair,
  BedDouble,
  Boxes,
  BrainCircuit,
  CircleDot,
  Compass,
  Cpu,
  DoorOpen,
  FlaskConical,
  HeartPulse,
  LayoutDashboard,
  Leaf,
  LifeBuoy,
  Microwave,
  Network,
  Orbit,
  PanelsTopLeft,
  Radio,
  Refrigerator,
  ShieldCheck,
  Snowflake,
  Telescope,
  TrendingUp,
  Users,
  Utensils,
  Wrench,
  Zap,
  type LucideIcon,
} from "lucide-react";

type Entry = readonly [shortName: string, department: string, icon: LucideIcon, purpose: string];

const control = "Командный отдел";
const operations = "Операционный отдел";
const research = "Отдел исследований";
const business = "Торговый отдел";
const habitat = "Служба быта";
const logistics = "Отдел снабжения";
const health = "Медицинский отдел";

const groups: Readonly<Record<string, string>> = {
  [control]: "Командование",
  [operations]: "Операции",
  [research]: "Наука",
  [business]: "Торговля",
  [habitat]: "Жилые",
  [logistics]: "Снабжение",
  [health]: "Медицина",
};

const catalog: Readonly<Record<number, Entry>> = {
  1: ["Пилотная", control, LayoutDashboard, "Пульт пилота с компактной кухней и столом."],
  2: ["Навигация", control, Compass, "Штурманы сверяют курс и выбирают маршрут к следующей звезде."],
  3: ["Совет", control, Users, "Командиры собираются у общей карты и распределяют вахты."],
  4: ["Аналитика", research, BrainCircuit, "Аналитики сверяют источники и готовят сводки для команды."],
  5: ["Торговля", business, TrendingUp, "Операторы следят за сделками и разбирают результат смены."],
  6: ["Контроль риска", business, ShieldCheck, "Дежурный проверяет лимиты и разбирает отклонения."],
  7: ["Радиорубка", research, Radio, "Связисты принимают сигналы и ведут журнал сообщений."],
  8: ["Разведка", research, Telescope, "Разведчики ищут обходы и предупреждают о препятствиях."],
  9: ["Вычисления", operations, Cpu, "Вычислительные узлы берут на себя расчёты и проверку гипотез."],
  10: ["Жилой блок", habitat, BedDouble, "Койки для отдыха и стол для совместных обедов."],
  11: ["Камбуз", habitat, Microwave, "Кухня переедет из пилотной. На её месте появится оборудование."],
  12: ["Кают-компания", habitat, Utensils, "Обеденные столы переедут сюда из пилотной и жилого блока."],
  13: ["Оранжерея", research, Leaf, "Садовники выращивают зелень для кухни и образцы для лаборатории."],
  14: ["Биолаборатория", research, FlaskConical, "Исследователи выводят новые сорта для оранжереи."],
  15: ["Медблок", health, HeartPulse, "Медики лечат пострадавших и следят за здоровьем экипажа."],
  16: ["Криогалерея", health, Snowflake, "Дежурная бригада следит за капсулами и пробуждает специалистов."],
  17: ["Машинное", operations, CircleDot, "Механики обслуживают двигатели и регулируют тягу."],
  18: ["Энергоблок", operations, Zap, "Инженеры распределяют питание и включают резерв при аварии."],
  19: ["Мастерская", operations, Wrench, "Техники чинят оборудование и собирают комплекты для ремонта."],
  20: ["Склад", operations, Boxes, "Кладовщики хранят детали и выдают материалы для сборки."],
  21: [
    "Холодильник",
    logistics,
    Refrigerator,
    "Здесь хранится урожай и запас провизии для дальнего перелёта.",
  ],
  22: ["Шлюз", operations, DoorOpen, "Техники надевают скафандры и выходят к внешним стыкам."],
  23: ["Стыковочный док", logistics, Orbit, "Док принимает грузовые капсулы и транспортные шаттлы."],
  24: ["Галерея", operations, Network, "Переход соединяет крылья и открывает путь к командному залу."],
  25: ["Каюты экипажа", habitat, Armchair, "Личные каюты дают экипажу тихое место для отдыха после вахты."],
  26: ["Обзорная", habitat, PanelsTopLeft, "Обзорная палуба собирает экипаж у звёздного иллюминатора."],
};

export const valid = (id: number) =>
  Number.isInteger(id) &&
  id > 0 &&
  id <= rules.prices.length &&
  Object.hasOwn(catalog, id);
type Size = { w?: number; d?: number };
export function cost(id: number, size?: Size): number {
  if (!valid(id)) throw new RangeError(tr("Неизвестный отсек"));
  const base = rules.prices[id - 1]!;
  if (id === 1 || size?.w === undefined || size.d === undefined) return base;
  return base + Math.ceil(Math.max(0, size.w * size.d - rules.baseArea - 1e-9) / rules.areaStep);
}

function classicPurpose(id: number, built: readonly number[], description: string) {
  let text = tr(description);
  if (id === 1) {
    if (built.includes(11) && built.includes(12))
      text = tr("Пост пилота с рабочим оборудованием. Стол в кают-компании.");
    else if (built.includes(11))
      text = tr("На месте кухни стоит рабочее оборудование. Обеденный стол рядом.");
    else if (built.includes(12)) text = tr("Пульт пилота с компактной кухней. Стол в кают-компании.");
  }
  if (id === 10 && built.includes(12)) text = tr("Четыре койки. Команда обедает в кают-компании.");
  if (id === 11 && built.includes(11))
    text = tr("Здесь готовят еду. В пилотной вместо кухни рабочее оборудование.");
  if (id === 12) {
    if (built.includes(12)) text = tr("Общее место для обеда. В пилотной и жилом блоке столов больше нет.");
    else if (!built.includes(10))
      text = tr("Стол переедет из пилотной. В жилом блоке останутся только койки.");
  }
  return text;
}

// Furnishings on a fitted floor are acquired separately. They do not move out of the cabin.
const fittedPurpose: Readonly<Record<number, string>> = {
  1: "Пост пилота с выходом в центральный переход.",
  10: "Здесь команда отдыхает между вахтами.",
  11: "Здесь готовят еду для экипажа.",
  12: "Общее место для обеда и встреч экипажа.",
};

export function describe(id: number, built: readonly number[], fitted?: Size) {
  const price = valid(id) ? cost(id, fitted) : 0;
  const [name, department, icon, description] = catalog[id] ?? [
    tr("Модуль"), tr("Верфь"), LifeBuoy, tr("Назначение не указано."),
  ];
  const text = fitted ? tr(fittedPurpose[id] ?? description) : classicPurpose(id, built, description);
  return { name: tr(name), department: tr(department), group: tr(groups[department] ?? department), price, icon, text };
}

export type LockReason = Readonly<{
  kind: "port" | "credits";
  text: string;
}>;

export function canOrder(
  id: number,
  built: readonly number[],
  available: readonly number[],
  credits: number,
  size?: Size,
): boolean {
  if (!valid(id) || id === 1 || built.includes(id) || !available.includes(id)) return false;
  if (!Number.isFinite(credits) || credits < cost(id, size)) return false;
  return true;
}

export function lockReason(
  id: number,
  built: readonly number[],
  available: readonly number[],
  credits: number,
  size?: Size,
): LockReason | null {
  if (built.includes(id)) return null;
  if (!valid(id) || id === 1 || !available.includes(id)) {
    return { kind: "port", text: tr("Нет стыка") };
  }
  const price = cost(id, size);
  const balance = Number.isFinite(credits) ? Math.max(0, Math.floor(credits)) : 0;
  if (!Number.isFinite(credits) || credits < price) {
    return { kind: "credits", text: needMaterials(Math.max(1, price - balance)) };
  }
  return null;
}

export function state(
  id: number,
  built: readonly number[],
  available: readonly number[],
  credits: number,
  paused: boolean,
  size?: Size,
) {
  if (built.includes(id)) return tr("На борту");
  if (!valid(id) || !available.includes(id)) return tr("Нет стыка");
  if (!Number.isFinite(credits) || credits < cost(id, size)) return tr("Мало материалов");
  if (paused) return tr("Пауза");
  return tr("Построить");
}
