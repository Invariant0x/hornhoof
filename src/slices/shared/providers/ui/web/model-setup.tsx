import { useState } from "react";
import { ApiError } from "#api";
import { Field, Select } from "#controls";
import { useCopy,type Copy } from "#locale";
import {type Kind} from "./client";
import {wording} from "./wording";
import s from "./providerLink.module.css";

const en={
 format:"API format",base:"API base URL",model:"Model ID",key:"API key",optional:"API key (optional)",glm:"Z.AI API key",
 fixed:"GLM-5.3-Flash · Z.AI",custom:"API format: OpenAI or Anthropic.",local:"The server address is on the selected computer.",
 submit:"Test and connect",checking:"Testing connection…",
 cost:"One short request will be sent; it may be billed.",
 bad:"Check the API format, base URL, model ID and key.",denied:"The provider rejected the key. Check your access.",
 funds:"The available balance is too low for this request.",budget:"The request cost cannot be bounded.",unknown:"Budget details are unavailable.",
 missing:"The selected model was not found.",busy:"A connection is already in progress.",limit:"The provider’s limit has been reached.",save:"Could not save the connection.",
 window:"Ollama gives this model a window of {n} tokens.",failed:"The model did not respond. Check the server address and try again.",listen:"On Linux Ollama listens only on 127.0.0.1 by default. Set OLLAMA_HOST=172.17.0.1: the ship sees that address, the internet does not.",slow:"The model did not answer in time. Try again: a large model may still be loading.",
 device:"Enter this code on the Kimi sign-in page.",ag:"Paste only the authorization code from Google below.",
 code:"Authorization code",signIn:"Sign in to Antigravity",expired:"Sign-in timed out. Try again.",
 kimi:"Sign-in with a one-time code.",antigravity:"Sign-in with a Google account.",grok:"Sign-in with a one-time code.",xai:"Make sure the xAI page shows this code.",
 agAccept:"By connecting, you accept",agTerms:"the Antigravity terms",
};
export const setupCopy:Copy<typeof en>={
 en,
 ru:{
 format:"Формат API",base:"Базовый URL API",model:"ID модели",key:"Ключ API",optional:"Ключ API (необязательно)",glm:"Ключ API Z.AI",
 fixed:"GLM-5.3-Flash · Z.AI",custom:"Формат API: OpenAI или Anthropic.",local:"Адрес сервера — на выбранном компьютере.",
 submit:"Проверить и подключить",checking:"Проверяем подключение…",
 cost:"Отправится один короткий запрос, он может быть платным.",
 bad:"Проверьте формат API, базовый адрес, модель и ключ.",denied:"Провайдер отклонил ключ. Проверьте доступ.",
 funds:"Недостаточно средств для запроса.",budget:"Нельзя ограничить стоимость запроса.",unknown:"Данные бюджета недоступны.",
 missing:"Не удалось найти выбранную модель.",busy:"Подключение уже выполняется.",limit:"Достигнут лимит провайдера.",save:"Не удалось сохранить подключение.",
 window:"Ollama даёт этой модели окно {n} токенов.",failed:"Модель не ответила. Проверьте адрес сервера и повторите попытку.",listen:"На Linux Ollama по умолчанию слушает только 127.0.0.1. Задайте OLLAMA_HOST=172.17.0.1: этот адрес видит корабль, а интернет нет.",slow:"Модель не успела ответить. Повторите попытку: большая модель может ещё загружаться.",
 device:"Введите этот код на странице входа Kimi.",ag:"Вставьте ниже только код авторизации из Google.",
 code:"Код авторизации",signIn:"Войти в Antigravity",expired:"Время входа истекло. Повторите.",
 kimi:"Вход по одноразовому коду.",antigravity:"Вход через аккаунт Google.",grok:"Вход по одноразовому коду.",xai:"Проверьте, что на странице xAI тот же код.",
 agAccept:"Подключая, вы принимаете",agTerms:"условия Antigravity",
 },
 "pt-BR":{
 format:"Formato da API",base:"URL base da API",model:"ID do modelo",key:"Chave de API",optional:"Chave de API (opcional)",glm:"Chave de API Z.AI",
 fixed:"GLM-5.3-Flash · Z.AI",custom:"Formato de API: OpenAI ou Anthropic.",local:"O endereço do servidor é do computador selecionado.",
 submit:"Testar e conectar",checking:"Testando conexão…",
 cost:"Será enviada uma solicitação curta; ela pode ser cobrada.",
 bad:"Confira o formato, o URL base, o modelo e a chave de API.",denied:"O provedor recusou a chave. Verifique seu acesso.",
 funds:"Saldo insuficiente para esta solicitação.",budget:"Não foi possível limitar o custo da solicitação.",unknown:"Os dados do orçamento estão indisponíveis.",
 missing:"Modelo não encontrado.",busy:"Já existe uma conexão em andamento.",limit:"O limite do provedor foi atingido.",save:"Não foi possível salvar a conexão.",
 window:"O Ollama dá a este modelo uma janela de {n} tokens.",failed:"O modelo não respondeu. Confira o endereço do servidor e tente novamente.",listen:"No Linux o Ollama escuta só em 127.0.0.1 por padrão. Defina OLLAMA_HOST=172.17.0.1: a nave vê esse endereço, a internet não.",slow:"O modelo não respondeu a tempo. Tente novamente: um modelo grande pode ainda estar carregando.",
 device:"Informe este código na página de acesso do Kimi.",ag:"Cole abaixo só o código de autorização do Google.",
 code:"Código de autorização",signIn:"Entrar no Antigravity",expired:"O prazo de acesso expirou. Tente de novo.",
 kimi:"Acesso com código de uso único.",antigravity:"Acesso com a conta do Google.",grok:"Acesso com código de uso único.",xai:"Confira se a página da xAI mostra este código.",
 agAccept:"Ao conectar, você aceita",agTerms:"os termos do Antigravity",
 },
};

export type ConfiguredKind="glm"|"custom_api"|"local_model"|"api"|"codex_api";
type Format="openai"|"anthropic";
export function setupKind(kind:Kind):kind is ConfiguredKind{
 return kind==="glm"||kind==="custom_api"||kind==="local_model"||kind==="api"||kind==="codex_api";
}

export function example(kind:ConfiguredKind,protocol:Format){
 if(kind==="local_model")return protocol==="openai"?"http://localhost:11434/v1":"http://localhost:8080";
 return protocol==="openai"?"https://openrouter.ai/api/v1":"https://openrouter.ai/api";
}

export type Typed={profile?:string;protocol:Format;baseUrl:string;model:string;key:string};

export function ModelSetup({kind,busy,typed}:{kind:ConfiguredKind;busy:boolean;typed?:Typed}){
 const t=useCopy(setupCopy);
 // Codex API: the sealed OpenAI endpoint (contract v2 §0), a key only.
 const fixed=kind==="glm"||kind==="api"||kind==="codex_api";
 const [format,choose]=useState<Format>(typed?.protocol??"openai");
 const [url,enter]=useState(()=>typed?.baseUrl??example(kind,"openai"));
 // An http address is a local model's: its key is optional.
 const local=kind==="local_model"||/^http:/i.test(url);
 return <>
  <div id="model-address-fields" hidden={fixed} className={s.address}>
    <label className={s.pick}>{t.format}
      <Select name="protocol" aria-label={t.format} disabled={fixed||busy} value={format} onChange={picked=>{
        const next=picked as Format;
        if(url===example(kind,"openai")||url===example(kind,"anthropic"))enter(example(kind,next));
        choose(next);
      }} options={[{value:"openai",label:"OpenAI Chat Completions"},{value:"anthropic",label:"Anthropic Messages"}]}/>
    </label>
    <Field name="baseUrl" label={t.base} type="url" inputMode="url" dir="ltr" value={url} onChange={e=>enter(e.currentTarget.value)}
      maxLength={2048} spellCheck={false} required={!fixed} disabled={fixed||busy} />
    <Field name="model" defaultValue={typed?.model} label={t.model} placeholder={local?"llama3.2":"openai/gpt-5"} maxLength={256} dir="ltr" autoCapitalize="off" spellCheck={false} required={!fixed} disabled={fixed||busy}/>
  </div>
  <Field name="key" defaultValue={typed?.key} label={kind==="glm"?t.glm:local?t.optional:t.key} type="password" autoComplete="off" dir="ltr" spellCheck={false}
   required={!local} disabled={busy} maxLength={4096} />
  <p>{t.cost}</p>
 </>;
}

export function modelValues(form:HTMLFormElement,kind:ConfiguredKind){
 const value=(name:string)=>(form.elements.namedItem(name) as HTMLInputElement).value.trim();
 // The field is left as typed: a refusal must not cost the key.
 const key=value("key")||undefined;
 if(key?!/^[!-~]{1,4096}$/.test(key):kind!=="local_model")throw Error(wording().invalidKey);
 if(kind==="glm"||kind==="api"||kind==="codex_api")return {key};
 return {key,protocol:value("protocol"),baseUrl:value("baseUrl"),model:value("model")};
}

/** `address` is what was typed: a program on the ship's own computer that was not reached may listen on its loopback only. */
export function setupError(error:unknown,t:typeof en,address=""){
 if(error instanceof ApiError&&error.status===502&&error.reason==="sign_in")return t.denied;
 const messages:Record<number,string>={400:t.bad,401:t.denied,402:t.funds,403:t.denied,404:t.missing,409:t.busy,422:t.budget,424:t.unknown,429:t.limit,500:t.save,504:t.slow};
 const said=error instanceof ApiError?(messages[error.status]??t.failed):t.failed;
 const own=/^https?:\/\/(127\.0\.0\.1|localhost)(?=[:/]|$)/i.test(address);
 return own&&error instanceof ApiError&&error.status===502?said+" "+t.listen:said;
}
