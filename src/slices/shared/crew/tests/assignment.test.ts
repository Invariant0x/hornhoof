import { expect, test } from "vitest";
import cardModelTsxSource from "../ui/web/CardModel.tsx?raw";
import connectTsxSource from "../ui/web/Connect.tsx?raw";
import editorTsxSource from "../ui/web/Editor.tsx?raw";
import excludeDialogTsxSource from "../ui/web/ExcludeDialog.tsx?raw";
import instructionBaseTsxSource from "../ui/web/InstructionBase.tsx?raw";
import memberProfileTsxSource from "../ui/web/MemberProfile.tsx?raw";
import personaTsxSource from "../ui/web/Persona.tsx?raw";
import planPickerTsxSource from "../ui/web/PlanPicker.tsx?raw";
import providerMarkTsxSource from "../ui/web/ProviderMark.tsx?raw";
import rosterTsxSource from "../ui/web/Roster.tsx?raw";
import transfersTsxSource from "../ui/web/Transfers.tsx?raw";
import aboardTsSource from "../ui/web/aboard.ts?raw";
import avatarsTsSource from "../ui/web/avatars.ts?raw";
import busyTsSource from "../ui/web/busy.ts?raw";
import catalogTsSource from "../ui/web/catalog.ts?raw";
import catalogReadTsSource from "../ui/web/catalogRead.ts?raw";
import chatGateTsSource from "../ui/web/chatGate.ts?raw";
import clientTsSource from "../ui/web/client.ts?raw";
import connectCopyTsSource from "../ui/web/connectCopy.ts?raw";
import connectedTsSource from "../ui/web/connected.ts?raw";
import connectionFlowTsSource from "../ui/web/connectionFlow.ts?raw";
import contactsTsSource from "../ui/web/contacts.ts?raw";
import crewCopyTsSource from "../ui/web/crewCopy.ts?raw";
import directoryTsSource from "../ui/web/directory.ts?raw";
import factsReaderTsSource from "../ui/web/factsReader.ts?raw";
import indexTsSource from "../ui/web/index.ts?raw";
import instructionsTsSource from "../ui/web/instructions.ts?raw";
import marksTsSource from "../ui/web/marks.ts?raw";
import migrateTsSource from "../ui/web/migrate.ts?raw";
import openCardTsSource from "../ui/web/openCard.ts?raw";
import peopleTsSource from "../ui/web/people.ts?raw";
import personalPlansTsSource from "../ui/web/personal-plans.ts?raw";
import profileTsSource from "../ui/web/profile.ts?raw";
import profileCopyTsSource from "../ui/web/profileCopy.ts?raw";
import profilesTsSource from "../ui/web/profiles.ts?raw";
import runsOnTsSource from "../ui/web/runsOn.ts?raw";
import savedTeamTsSource from "../ui/web/savedTeam.ts?raw";
import skillsTsSource from "../ui/web/skills.ts?raw";
import staffingTsSource from "../ui/web/staffing.ts?raw";
import useExclusionTsxSource from "../ui/web/useExclusion.tsx?raw";
import viewTsxSource from "../ui/web/view.tsx?raw";

// Every file of the screen, named one by one (a slice may not glob outside its own folder): a new file of ui/web is added here.
const sources: Record<string, string> = {
  "../ui/web/CardModel.tsx": cardModelTsxSource,
  "../ui/web/Connect.tsx": connectTsxSource,
  "../ui/web/Editor.tsx": editorTsxSource,
  "../ui/web/ExcludeDialog.tsx": excludeDialogTsxSource,
  "../ui/web/InstructionBase.tsx": instructionBaseTsxSource,
  "../ui/web/MemberProfile.tsx": memberProfileTsxSource,
  "../ui/web/Persona.tsx": personaTsxSource,
  "../ui/web/PlanPicker.tsx": planPickerTsxSource,
  "../ui/web/ProviderMark.tsx": providerMarkTsxSource,
  "../ui/web/Roster.tsx": rosterTsxSource,
  "../ui/web/Transfers.tsx": transfersTsxSource,
  "../ui/web/aboard.ts": aboardTsSource,
  "../ui/web/avatars.ts": avatarsTsSource,
  "../ui/web/busy.ts": busyTsSource,
  "../ui/web/catalog.ts": catalogTsSource,
  "../ui/web/catalogRead.ts": catalogReadTsSource,
  "../ui/web/chatGate.ts": chatGateTsSource,
  "../ui/web/client.ts": clientTsSource,
  "../ui/web/connectCopy.ts": connectCopyTsSource,
  "../ui/web/connected.ts": connectedTsSource,
  "../ui/web/connectionFlow.ts": connectionFlowTsSource,
  "../ui/web/contacts.ts": contactsTsSource,
  "../ui/web/crewCopy.ts": crewCopyTsSource,
  "../ui/web/directory.ts": directoryTsSource,
  "../ui/web/factsReader.ts": factsReaderTsSource,
  "../ui/web/index.ts": indexTsSource,
  "../ui/web/instructions.ts": instructionsTsSource,
  "../ui/web/marks.ts": marksTsSource,
  "../ui/web/migrate.ts": migrateTsSource,
  "../ui/web/openCard.ts": openCardTsSource,
  "../ui/web/people.ts": peopleTsSource,
  "../ui/web/personal-plans.ts": personalPlansTsSource,
  "../ui/web/profile.ts": profileTsSource,
  "../ui/web/profileCopy.ts": profileCopyTsSource,
  "../ui/web/profiles.ts": profilesTsSource,
  "../ui/web/runsOn.ts": runsOnTsSource,
  "../ui/web/savedTeam.ts": savedTeamTsSource,
  "../ui/web/skills.ts": skillsTsSource,
  "../ui/web/staffing.ts": staffingTsSource,
  "../ui/web/useExclusion.tsx": useExclusionTsxSource,
  "../ui/web/view.tsx": viewTsxSource,
};

test("the crew screen does not offer a separate computer assignment or call the machines slice", () => {
  for (const [file, text] of Object.entries(sources)) {
    expect(text, file).not.toContain("shared/machines");
    expect(text, file).not.toContain("/api/shared/crew/assign");
  }
});
