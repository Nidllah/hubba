# Changelog

Alla versioner av hubba, nyast först. Hela texten för varje version finns på
[Releases-sidan](https://github.com/Nidllah/hubba/releases) och i appen under
Settings → What's new.

Versioner skrivs `MAJOR.MINOR.<release>`. Vi är på 0.x tills hubba kan allt som
KDE Connect kan (då blir det 1.0).

## 0.2.17 (2026-12-09)

Musen fastnar inte, anteckningar försvinner aldrig, snabbare synk och sök (T-91, T-90, T-92, T-93, T-85, T-86).

- **Ctrl+Alt+Del ger alltid tillbaka musen:** förut kunde musen fastna när den var på en annan dator (klick fungerade bara i Aktivitetshanteraren, och musen frös på båda datorerna tills hubba stängdes). Samma sak om något annat tar över datorn medan musen är borta, t.ex. en UAC-ruta: musen kommer hem i stället för att fastna (T-91).
- **Ändringar i tasks syns på den andra datorn nästan direkt** (förut upp till ~3 s). När wifi slås av och på hittar enheterna varandra på någon sekund i stället för 5-10 s (T-90).
- **"Ask an agent to merge"** visar nu "✓ Prompt copied" och en rad om att klistra in den till din AI. AI-verktygen för konflikter säger tydligt om en konflikt redan är löst (när, var, vad som behölls) och tar både "T-88" och konfliktens id (T-90).
- **En anteckning du börjat skriva försvinner aldrig:** den sparas medan du skriver och läggs till när du stänger tasken, byter task eller nästa gång hubba startar (även efter en krasch) (T-92).
- **Taskens rubrik ligger kvar högst upp** när du scrollar i en lång task: nummer, titel, Copy for Claude och krysset (T-93).
- **Snabbare sök (Ctrl+K):** hubba förbereder texten i dina tasks en gång och gör bara om de som ändrats. Ca 85 % mindre arbete per tangenttryck (ca 17,6 → 1,9 miljoner instruktioner). Gäller även AI:ns `hubba_search` (T-85).
- **Ett ounderhållet paket (chrono) är borta:** hubba frågar operativsystemet direkt om lokal tid. Inget syns, och Linux-filen blev ca 70 KB mindre (T-86).

## 0.2.16 (2026-12-08)

Starta med datorn, säkerhetsfixar och snabbare sök (T-78, T-82).

- **hubba kan starta när du loggar in:** Settings → General → Window → *Start hubba when I log in*. Den startar dold i tray-ikonen, så enheter och synk är igång direkt utan att fönstret hoppar upp. Gäller bara den dator du slår på den på, och är avstängd från början. På Steam Deck startar den bara i skrivbordsläget, aldrig i spelläget. En AI kan slå på/av den med `hubba_update_settings` (`start_at_login`). Avinstallation tar bort den (T-78).
- **Ljus/mörk-ikonen i den smala sidomenyn** visar nu samma sak som på versionsraden: en måne när det är mörkt (förut en sol) (T-78).
- **Windows: att hitta andra enheter automatiskt kunde sluta fungera** om hubba startade inom en timme efter att datorn startats om. Fixat, viktigt nu när hubba kan starta med datorn (T-82).
- **Säkerhet:** biblioteket som läser JSON (data från dina andra enheter och från AI-agenter) hade tre kända säkerhetshål, bland annat att en elak fil från en annan enhet kunde krascha hubba. Uppdaterat (T-82).
- **Snabbare sökfält:** en sökning över 300 tasks kräver 27 % mindre arbete och 79 % färre minnesallokeringar per tangenttryck (T-82).
- **Fler automatiska kontroller:** strängare kodgranskning (735 anmärkningar åtgärdade), koll mot säkerhetshål och licenser, och en prestandabudget som stoppar ändringar som gör hubba långsammare, tyngre eller större. Varje natt körs dessutom långtester: 300 uppkopplingar mellan enheter, 10 minuters vila och Miri som letar minnesfel (T-82).

## 0.2.15 (2026-12-08)

Mindre minne och fixar för Steam Deck (T-74, T-75, T-76).

- **Windows: ungefär 220 MB mindre minne.** Fönstret ritas nu med OpenGL i stället för Vulkan (i vårt test ca 379 → 107 MB). Datorer utan OpenGL-drivrutin (t.ex. via Fjärrskrivbord) ritar som förut (T-74).
- **hubba kan stå igång i flera dagar utan att minnet kryper uppåt:** varje gång datorerna tappade och återtog kontakten blev en kopia av en synkad bild kvar i minnet. En uppkoppling mot en annan enhet vaknar nu en gång i sekunden i stället för 25 när inget händer. På Windows läses urklippet bara när något faktiskt kopierats, och på Linux blir program som hubba startar inte kvar som "zombieprocesser" (T-74).
- **Bilder i uppgifter tar mycket mindre minne:** miniatyrerna laddas i liten storlek, hela bilden bara när du klickar upp den, och allt släpps när du stänger uppgiften (förut ca 15 MB per skärmdump). Miniatyrerna blir också skarpare (T-74).
- **En nyss parad enhet (t.ex. Steam Deck) syns direkt i Arrange screens**, utan omstart. Kommandon och länkar i ⋯-menyn fungerar också direkt efter parning. Är listan tom fast en enhet är ansluten står det vilken knapp som ska slås på där (T-75).
- **Krysset fungerar på Steam Deck och andra Wayland-skrivbord** (KDE Plasma, GNOME): hubba läggs i tray-ikonen som på Linux Mint och Windows. "Quit hubba" avslutar alltid helt inom några sekunder (T-76).

## 0.2.14 (2026-12-07)

Första versionen av att dela mus och tangentbord över skärmkanten (T-12). Inte testat på riktiga datorer än, så säg till om något krånglar.

- **Dra musen över skärmkanten till en annan enhet** (Windows → t.ex. Steam Deck i skrivbordsläge eller Linux Mint): tangentbordet skriver där, och du drar tillbaka över samma kant för att komma hem. Att skicka mus från Linux kommer senare (T-12).
- **Placera enheterna bredvid skärmarna:** Devices → This computer → **Arrange…** vid "Screen layout". Dra enheten dit du vill ha den så fäster den mot närmaste skärmkant, som i Windows skärminställningar. En AI kan göra samma sak med `devices_place_screen` (T-12).
- **Urklippet följer med musen:** kopiera på PC:n, dra musen till Steam Decken och klistra in där, och tvärtom. Gäller även när automatisk urklippsdelning är avstängd, utan notis (T-12).
- **Ny brytare:** "Let my devices control the mouse and keyboard here". Stäng av den om en dator inte ska kunna styras från en annan (T-12).

## 0.2.13 (2026-12-06)

- **Ctrl+Z flyttar tillbaka kort** på Tasks-sidan, senaste flytten först (upp till 30). Gäller både dra-och-släpp och status-knapparna. En liten notis visar vad som hände, t.ex. "T-12 moved back to In progress". Har kortet ändrats av någon annan sedan (AI via MCP, annan dator) rörs det inte. Ctrl+Z i ett textfält ångrar text som vanligt (T-68).
- **Musens sidoknappar går bakåt och framåt** i hubba, som i en webbläsare: mellan sidor och inom en sida (öppnad task, en enhets sida). Alt+← / Alt+→ gör samma sak. Välj knappar i Settings → General → *Back and forward* (T-71).
- **Snyggare Tag colours och Theme:** hovra över en taggs namn och klicka för att byta namn (pennan är borta). Färgen är en liten ruta som öppnar paletten. Listan visar ett par taggar och tonar ut; pilen visar alla. Theme är en ruta: "● Dark · Indigo ▾" (T-73).
- **Diskret ljus/mörk-knapp:** knappen och accentprickarna nere till vänster är borta. En liten ikon längst till höger på versionsraden byter mellan ljust och mörkt; accentfärgerna finns i Settings → Appearance (T-65).
- **Allt klickbart känns klickbart:** handpekare vid hover, mjuk bakgrund på textknappar, understruken länk, och ✕ blir röda (T-69).
- **Korten får storlek efter prio:** Low- och Medium-kort är lite lägre, så High-korten sticker ut mer (T-64).
- **Board-listan:** namnet står inte längre klistrat mot kanten, och "New board…" ser ut som ett fält med "+ Add" bredvid (T-67).
- **My commands** (Devices → Settings på min dator) ligger under en hopfällbar **Advanced**-flik, med ett litet **?** för förklaringen (T-70).
- **Ny README:** beskriver hubba som ett tomt skal som du fyller med egna plugins, med Tasks och Devices som de två första, och hur du (eller en AI) gör ett eget plugin (T-66).

## 0.2.12 (2026-12-06)

- **Ingen "All tasks" längre, en board i taget:** Tasks visar alltid en board, den du senast var inne på (på varje dator). "All tasks" är borta ur board-menyn. Alla tasks som inte låg på någon board (t.ex. T-50 som bara hade "issue") fick taggen "hubba", så inget försvann. Det sker automatiskt, även för tasks som kommer från en dator med äldre hubba. Board-taggen är låst: en task kan inte tappa sin board (✕ saknas på den), och lägger du till en annan boards tagg flyttas tasken dit. Tar du bort en board flyttas dess tasks till den board du har öppen, och den sista boarden går inte att ta bort. Board-taggar tas bort via board-menyn, inte i Settings. Nya tasks hamnar på den öppna boarden, även när en AI skapar dem (T-59).
- **Sök i en board med @:** skriv `@hubba` i sökfältet för att bara söka bland tasks på hubba-boarden, t.ex. `@hubba login`. Början av namnet räcker (`@hub`), och bara `@hubba` listar boardens tasks. Fungerar också för AI:n i `hubba_search` (T-59).
- **hubba drar nästan ingen ström när den bara står öppen:** fönstret ritades om varje sekund för att se om något ändrats (t.ex. av en AI via MCP eller en annan dator). Nu tittar en liten bakgrundstråd bara på datafilerna och ritar om först när något faktiskt ändrats. I vila gick CPU från ca 3 % till 0,1 % i vårt test. Ändringar från AI och andra enheter syns fortfarande inom en sekund, och synk i bakgrunden (tray) fungerar som förut. Stänger du av Devices stannar nätverket direkt (T-56).
- **Lugnare sidomeny:** siffran vid Tasks är borta. Devices visar inte längre "● 2", utan blir svagt grön när någon enhet är ansluten, med ett litet grönt streck under ikonen per ansluten enhet (grå när ingen är ansluten). En parkopplingsfråga visas som ett litet orange "!". Samma sak i den ihopfällda menyn (T-53).
- **Byt namn på taggar:** i Settings → Appearance → Tag colors finns nu en ✎ bredvid ✕. Skriv det nya namnet och tryck Enter (Esc avbryter), t.ex. "hubba" → "Hubba". Namnet byts på alla tasks, taggen behåller sin färg, och en board med samma namn byter namn med den. Ändringen synkas till dina andra datorer. Finns det nya namnet redan frågar hubba "Join them?" och slår ihop taggarna, så att ingen task får samma tagg två gånger. AI:n kan göra samma sak med MCP-verktyget `tasks_rename_tag` (T-61).
- **Anslutningen mellan datorer bryts inte längre slumpmässigt på Windows:** länken väntade på data med en mycket kort läs-timeout på nätverkssocketen. På Windows hamnar en socket i ett odefinierat läge när en sådan timeout slår till, och då och då dog anslutningen med "Overlapped I/O operation is in progress" (os error 997). Nu läser en egen tråd socketen utan timeout. Ingen data gick förlorad när det hände (anslutningen kopplade bara upp igen), men det kunde avbryta en filöverföring som sedan fick fortsätta. Det här var också orsaken till att ett Devices-test ibland föll på Windows i CI (T-63).
- **Snabbt till tagginställningarna:** bredvid "+ Add" i task-panelen finns nu en liten ⚙. Den tar dig direkt till Settings → Appearance med Tag colors utfällt, där du byter färg, namn (✎) eller tar bort (✕) taggar (T-46).
- **Fäll ihop kolumner eller lägg dem åt sidan:** varje kolumn har två små pilar uppe till höger. ⌃ fäller ihop kolumnen (de första korten tonar ut, ⌄ fäller ut igen). › lägger undan kolumnen som en smal remsa med namn och antal, så att de andra blir bredare; klick på remsan tar tillbaka den, och du kan dra kort till den. Done är ihopfälld från början. Valen sparas per dator. AI:n kan göra samma sak via `tasks_set_board_view` (T-60).
- **Riktig hubba-logga i sidomenyn:** loggan (samma som i titelraden) ersätter den lila platshållaren, och "hubba" skrivs i det rundade typsnittet Nunito. Klick på loggan eller namnet tar dig hem till Tasks och stänger Settings och öppen task (T-58).
- **Ny Devices-sida:** This computer ligger överst och dina parade enheter under. Klicka på en enhet så öppnas dess inställningar i en panel från höger, med reglage i stället för bockar. Send files och Send clipboard sitter kvar på kortet; Lock, Sleep, Restart, Shut down, egna kommandon och Open link finns under ···. Släpp filer direkt på en enhets kort för att skicka dit. "Share clipboard automatically" är avstängt som standard på nya installationer (dina sparade val ändras inte). Sidan blir inte bredare än fönstret när det är smalt (T-43).
- **Tavlan hoppar inte när du ändrar fönstrets storlek:** sidomenyn krymper till ikoner först, och tavlan går till en kolumn först när det verkligen blir trångt (T-62).

## 0.2.11 (2026-12-06)

- **"ui"-taggen ser normal ut på Windows:** korta taggar (som "ui") var nästan runda, och då ritades tunna streck genom dem på Windows. Korta taggar är nu alltid lite bredare än höga, så de blir riktiga piller. Strecken flyttade sig när musen var över "+ Add", eftersom listan då hamnade en bråkdels pixel annorlunda; formen har nu inga kanter med noll längd kvar (T-49, #44, #46).
- **Smala fönster (mobil-stil):** när fönstret blir smalt visas en kolumn i taget, med ◀ ▶ och flikar (To do / In progress / Done) överst för att byta. Sidomenyn krymper till bara ikoner (namnen syns när du håller musen över), och task-panelen glider in från höger över kolumnen. Kort visar högst två rader taggar, resten blir "+N" (håll musen över för att se dem). Fönstret kan nu göras mycket smalare än förut (T-57, #45).
- **Settings öppnas alltid på General**, oavsett var du var sist (T-42, #46).
- **"Tag colors" är ihopfälld** varje gång du öppnar Settings → Appearance, även om du lämnade den öppen (T-45, #46).
- **Issues överst:** issues (taggen issue/bug) ligger nu alltid överst i kolumnerna när de sorteras på prioritet, oavsett prioritet (T-55, #47).

## 0.2.10 (2026-12-06)

- **Pilar och ikoner syns på Windows:** pilarna i menyerna (t.ex. "Tasks ⏷", "Priority ⏷"), ✕, ⧉ med flera blev fyrkanter på Windows. hubba har nu en egen liten symbolfont inbakad, så de ser likadana ut på alla datorer (T-48, #42).
- **Taggar i smala fönster:** en tagg bryts inte längre en bokstav per rad när kolumnen är smal ("Future_plans" blev en lodrät stapel). Hela taggen flyttar ner till nästa rad i stället, och en tagg som är bredare än hela kortet kortas med … (hela namnet syns när du håller musen över) (T-54, #43).
- **Tagg-listan under "+ Add"** ritas på samma nya sätt: taggarna radbryts snyggt inom rutan i stället för att listan växer åt sidan, vilket ska ta bort de konstiga strecken i taggarna (T-49, #43).

## 0.2.9 (2026-12-06)

- **"Restart to finish update" startar om hubba på Linux** igen (#32).
- **Bilder i tasks:** klistra in en skärmbild (Ctrl+V) i en uppgift, klicka för full storlek (#33).
- **Ta bort taggar:** ett litet ✕ vid varje tagg i Settings tar bort taggen från alla uppgifter (#34).
- **Tydligare knappar på tavlan:** "Copy all" och sorteringen lyser upp när musen är över dem (#35).
- **Kopiera ett kort direkt:** håll musen över task-numret (t.ex. T-34) och klicka för att kopiera tasken till Claude (#36).
- **Hjälp i task-panelen:** ett litet ? nere till höger förklarar fälten (Description, Notes, Taggar, Bilder …). Blått tills du öppnat det en gång, sen diskret grått (#37).
- **Flera task-boards:** klicka på "Tasks: hubba ⏷" högst upp för att byta board, söka, skapa nya eller se alla tasks. Varje board är en tagg, och nya tasks hamnar i den board du står i. Antalet tasks syns bara i menyn (#38).
- **AI-verktygen:** skriver en AI fel namn på ett verktyg får den nu veta det, och vilka verktyg som finns, i stället för att få höra att Tasks är avstängt (#39).
- **Säker borttagning:** allt som tas bort frågar "Är du säker?" först (klara tasks kan hoppa över frågan), en "Undo"-notis visas i 8 sekunder (eller Ctrl+Z), och borttagna tasks hamnar i en papperskorg längst ned i board-menyn där de kan återställas i 30 dagar (#40).

## 0.2.8 (2026-12-05)

- **Settings har en sidomeny** med sektioner, och taggfärgerna går att fälla ihop (#30).
- **"What's new" är kortad** till de första raderna, med "Show all" för att läsa allt (#23).
- **Länk till GitHub** bredvid versionen och under Settings → About (#24).
- **Enheter:** Lås är huvudknappen för andra datorer, resten ligger i en meny (#25),
  och du kan öppna en länk på en annan dator (#26).
- **Tasks:** "Copy for Claude" på varje uppgift och per kolumn (#27), och du väljer
  taggar genom att klicka i uppgiftens detaljer (#29).
- **Avinstallera hubba** från Installerade appar, Settings eller `hubba uninstall` (#28).

## 0.2.7 (2026-12-05)

- **Tydligare uppgiftstavla:** färgade taggar som går att klicka för att filtrera,
  sortering per kolumn, nedtonade Done-kort och hela kortet följer med när du drar (#19).
- **Notiser** när en fil eller ett skickat urklipp kommer fram, med en ruta för att
- **Fäll ihop kolumner på tavlan:** varje kolumn har två små pilar uppe till höger. ⌃ fäller ihop kolumnen så att bara de första korten syns och tonar ut nedåt, med en liten ⌄ under. Klicka på ⌄, det utonade partiet eller ⌄ i rubriken för att visa alla kort igen. › lägger undan kolumnen som en smal remsa med namn och antal, så att de andra kolumnerna blir bredare. Klicka på remsan för att få tillbaka den, och du kan fortfarande dra kort till den. Done är ihopfälld från början, och hubba kommer ihåg dina val på varje dator, även efter omstart. AI:n kan göra samma sak med `tasks_set_board_view` (`collapsed` och `aside`) (T-60).
  stänga av dem (#20).
- **Enheter visar vilken hubba-version** den andra datorn kör, och säger till om
  någon av dem behöver uppdateras (#16).
- **Uppdateringen fungerar på långsamt nät:** ingen tidsgräns, fortsätter där den
  slutade om den bryts, och visar procent (#17). Den försöker också igen själv när
  nätet hackar (#15).
- **Settings-sidan går att scrolla**, så hela "What's new" syns, och Updates ligger överst (#18).
- Versionen du kör syns längst ned i vänstra hörnet (#21).

## 0.2.6 (2026-12-05)

- Versioner släpps när Filip säger "släpp", med samlade anteckningar (#8, #13).
- Tasks synkas mellan valda datorer, Refresh-knapp och nätverksadress på Enheter (#7).
- **Connect to Claude** i Settings, och Claude kan göra allt du kan göra i hubba via MCP (#9, #12).
- hubba fortsätter köra i systemfältet när fönstret stängs, och har fått sin ikon (#10).
- Kör kommandon på en annan dator: lås, vila, starta om, stäng av och egna skript (#11).

## 0.1.5 (2026-12-05)

- Tasks synkas automatiskt mellan parkopplade datorer, och inget går förlorat vid
  konflikter (#6).

## 0.1.4 (2026-12-05)

- Versionsnummer som 0.1.4 i stället för "build 4", och "What's new" i Settings (#4).

## Build 3 (2026-12-05)

- Enheter: parkoppla datorer över wifi, delat urklipp och skicka filer (#3).

## Build 2 (2026-12-05)

- Linux-versionen startar även på äldre distributioner, t.ex. Linux Mint 22 (#2).

## Build 1 (2026-12-05)

- Första versionen: plugins, sökning, uppgiftstavla, MCP-server och självuppdatering (#1).
