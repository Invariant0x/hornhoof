import { useState } from "react";
import { ChevronDown } from "lucide-react";
import { ApiError } from "#api";
import { Field } from "#controls";
import { useCopy,type Copy } from "#locale";
import {takeApiKey, type Kind} from "./client";
import s from "./providerLink.module.css";

const en={
 format:"API format",base:"API base URL",model:"Model ID",key:"API key",optional:"API key (optional)",glm:"Z.AI API key",
 fixed:"GLM-5.3-Flash · Z.AI",custom:"Connect a model with the OpenAI or Anthropic API format.",local:"Use the model ID and server address on the selected computer.",
 submit:"Test and connect",checking:"Testing connection…",
 cost:"This sends one short test request. Your provider may bill it. The selected machine stores the settings after a successful test.",
 bad:"Check the API format, base URL, model ID and key.",denied:"The provider rejected the key. Check your access.",
 funds:"The available balance is too low for this request.",budget:"The request cost cannot be bounded.",unknown:"Budget details are unavailable.",
 missing:"The selected model was not found.",busy:"A connection is already in progress.",limit:"The provider’s limit has been reached.",save:"Could not save the connection.",
 failed:"The model did not respond. Check the server address and try again.",
 device:"Copy your one-time code. Enter it on the Kimi sign-in page and approve access.",ag:"Open Google sign-in for Antigravity, approve access and paste only the authorization code below.",
 code:"Authorization code",signIn:"Sign in to Antigravity",expired:"Sign-in expired. Try again.",
 kimi:"Connect your Kimi subscription with a one-time device code.",antigravity:"Connect Antigravity through your Google account.",
};
export const setupCopy:Copy<typeof en>={
 en,
 ru:{
 format:"Формат API",base:"Базовый URL API",model:"Идентификатор модели",key:"Ключ API",optional:"Ключ API (необязательно)",glm:"Ключ API Z.AI",
 fixed:"GLM-5.3-Flash · Z.AI",custom:"Подключите модель с форматом API OpenAI или Anthropic.",local:"Укажите модель и адрес сервера на выбранном компьютере.",
 submit:"Проверить и подключить",checking:"Проверяем подключение…",
 cost:"Отправится один короткий запрос. Провайдер может списать за него плату. После успешной проверки настройки сохранятся на выбранной машине.",
 bad:"Проверьте формат API, базовый адрес, модель и ключ.",denied:"Провайдер отклонил ключ. Проверьте доступ.",
 funds:"Недостаточно средств для запроса.",budget:"Нельзя ограничить стоимость запроса.",unknown:"Данные бюджета недоступны.",
 missing:"Не удалось найти выбранную модель.",busy:"Подключение уже выполняется.",limit:"Достигнут лимит провайдера.",save:"Не удалось сохранить подключение.",
 failed:"Модель не ответила. Проверьте адрес сервера и повторите попытку.",
 device:"Скопируйте одноразовый код, введите его на странице входа Kimi и подтвердите доступ.",ag:"Откройте вход Google для Antigravity, подтвердите доступ и вставьте ниже только код авторизации.",
 code:"Код авторизации",signIn:"Войти в Antigravity",expired:"Время входа истекло. Повторите попытку.",
 kimi:"Подключите подписку Kimi по одноразовому коду устройства.",antigravity:"Подключите Antigravity через свой аккаунт Google.",
 },
 "pt-BR":{
 format:"Formato da API",base:"URL base da API",model:"ID do modelo",key:"Chave de API",optional:"Chave de API (opcional)",glm:"Chave de API Z.AI",
 fixed:"GLM-5.3-Flash · Z.AI",custom:"Conecte um modelo com o formato de API da OpenAI ou Anthropic.",local:"Use o ID do modelo e o endereço do servidor no computador selecionado.",
 submit:"Testar e conectar",checking:"Testando conexão…",
 cost:"Será enviada uma solicitação curta de teste. Seu provedor pode cobrar por ela. Após a confirmação, as configurações serão salvas no computador escolhido.",
 bad:"Confira o formato, o URL base, o modelo e a chave de API.",denied:"O provedor recusou a chave. Verifique seu acesso.",
 funds:"Saldo insuficiente para esta solicitação.",budget:"Não foi possível limitar o custo da solicitação.",unknown:"Os dados do orçamento estão indisponíveis.",
 missing:"Modelo não encontrado.",busy:"Já existe uma conexão em andamento.",limit:"O limite do provedor foi atingido.",save:"Não foi possível salvar a conexão.",
 failed:"O modelo não respondeu. Confira o endereço do servidor e tente novamente.",
 device:"Copie o código de uso único, insira-o na página de acesso do Kimi e autorize o acesso.",ag:"Abra a página de login do Google para o Antigravity, autorize o acesso e cole apenas o código de autorização abaixo.",
 code:"Código de autorização",signIn:"Entrar no Antigravity",expired:"O prazo de acesso expirou. Tente novamente.",
 kimi:"Conecte sua assinatura Kimi com um código de dispositivo de uso único.",antigravity:"Conecte o Antigravity com sua conta do Google.",
 },
};

export type ConfiguredKind="glm"|"custom_api"|"local_model"|"api";
type Format="openai"|"anthropic";
export function setupKind(kind:Kind):kind is ConfiguredKind{
 return kind==="glm"||kind==="custom_api"||kind==="local_model"||kind==="api";
}

export function example(kind:ConfiguredKind,protocol:Format){
 if(kind==="local_model")return protocol==="openai"?"http://localhost:11434/v1":"http://localhost:8080";
 return protocol==="openai"?"https://openrouter.ai/api/v1":"https://openrouter.ai/api";
}

export function ModelSetup({kind,busy}:{kind:ConfiguredKind;busy:boolean}){
 const t=useCopy(setupCopy);
 const fixed=kind==="glm"||kind==="api";
 const [format,choose]=useState<Format>("openai");
 const [url,enter]=useState(()=>example(kind,"openai"));
 const local=kind==="local_model";
 return <>
  <div id="model-address-fields" hidden={fixed} className={s.address}>
    <label className={s.pick}>{t.format}
      <select name="protocol" disabled={fixed||busy} value={format} onChange={event=>{
        const next=event.target.value as Format;
        if(url===example(kind,"openai")||url===example(kind,"anthropic"))enter(example(kind,next));
        choose(next);
      }}>
        <option value="openai">OpenAI Chat Completions</option>
        <option value="anthropic">Anthropic Messages</option>
      </select>
      <ChevronDown aria-hidden/>
    </label>
    <Field name="baseUrl" label={t.base} type="url" inputMode="url" dir="ltr" value={url} onChange={e=>enter(e.currentTarget.value)}
      maxLength={2048} spellCheck={false} required={!fixed} disabled={fixed||busy} />
    <Field name="model" label={t.model} maxLength={256} dir="ltr" autoCapitalize="off" spellCheck={false} required={!fixed} disabled={fixed||busy}/>
  </div>
  <Field name="key" label={kind==="glm"?t.glm:local?t.optional:t.key} type="password" autoComplete="off" dir="ltr" spellCheck={false}
   required={!local} disabled={busy} maxLength={4096} />
  <p>{t.cost}</p>
 </>;
}

export function modelValues(form:HTMLFormElement,kind:ConfiguredKind){
 const keyField=form.elements.namedItem("key") as HTMLInputElement;
 const key=kind==="local_model"&&!keyField.value.trim()?undefined:takeApiKey(keyField,true);
 if(kind==="glm"||kind==="api")return {key};
 const value=(name:string)=>(form.elements.namedItem(name) as HTMLInputElement).value.trim();
 return {key,protocol:value("protocol"),baseUrl:value("baseUrl"),model:value("model")};
}

export function setupError(error:unknown,t:typeof en){
 const messages:Record<number,string>={400:t.bad,401:t.denied,402:t.funds,403:t.denied,404:t.missing,409:t.busy,422:t.budget,424:t.unknown,429:t.limit,500:t.save};
 return error instanceof ApiError?(messages[error.status]??t.failed):t.failed;
}
