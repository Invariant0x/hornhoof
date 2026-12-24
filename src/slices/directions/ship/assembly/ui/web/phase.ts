import { currentLanguage, type Language } from "#locale";
export const clamp = (p: number) => Math.min(1, Math.max(0, p));

export function ease(p: number, start: number, end: number) {
  const t = clamp((p - start) / (end - start));
  return t * t * (3 - 2 * t);
}

/** The flight renderer reveals the finished GLB along the same vertical plane. */
export function handoff(p: number) {
  return -0.99 + 3.84 * clamp((p - 0.68) / 0.29);
}

const labels = {
  en: [
    "Technician deployed",
    "Installing the base",
    "Assembling the frame",
    "Welding trusses",
    "Fitting wall panels",
    "Pressure test",
    "Docked",
  ],
  ru: [
    "Выход техника",
    "Монтаж основания",
    "Сборка каркаса",
    "Сварка ферм",
    "Обшивка отсека",
    "Проверка герметичности",
    "Отсек пристыкован",
  ],
  "pt-BR": [
    "Técnico a postos",
    "Instalando a base",
    "Montando a estrutura",
    "Soldando as treliças",
    "Montando os painéis",
    "Teste de vedação",
    "Acoplado",
  ],
};
const limits = [0.11, 0.27, 0.4, 0.61, 0.82, 1, Infinity];
export function stage(progress: number, language: Language = currentLanguage()): string {
  return labels[language][limits.findIndex((limit) => progress < limit)]!;
}
