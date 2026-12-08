# Storycraft workspace guide

[Quick start](../README.md#quick-start) · [Production](#production) · [Sequencer](#sequencer) · [Concepts](#concepts) · [Library](#library) · [Settings](#settings)

These screens are from the Linux **Storycraft 0.0.1-rc3** desktop app with *Harbor Study*, a fictional offline example. On a narrow layout, the left rail may show icons without labels: hover or focus an icon for its name.

## Production

![Production List showing two scenes and three lettered shots in the North Pier scene](images/production.webp)

1. In **List**, pick a collection and scene. **Add scene** starts a new scene. Within a scene, **Add to scene** offers a **Shot**, an **Audio cue**, or an untimed **Attach reference**. Scene numbers and shot letters reflect their order in the cut.
2. Click a shot’s name or arrow to open it. Click a video’s play button to preview it in its card. Use the **Shot list** icon or **Browse shots** to find another shot.
3. Use **Drafts** to save and compare alternate scene and shot writing. Applying a writing draft does not replace media, trims or shot order.
4. **Graph** in Production opens linked production canvases. Use it for canvas shots and their references; the numbered **List** is the storyboard. To load or work with a Studio canvas through an agent, see [Production through Storycraft MCP](MCP-WORKFLOW.md).

### Inspect and generate a take

![A selected video in Production, with the take strip and the Image, Video and Audio tabs in Inspector](images/shot-inspector.webp)

- Select the right-edge **Inspector** icon to see shot details. **Regenerate…** opens the generation controls without submitting anything. Choose **Image**, **Video** or **Audio**.
- For a new image or video, write the prompt, type `@` to locate a concept, then check the references in the Inspector. In **Video**, **Concept references** uses named references; **Start frame** uses an exact opening image or pinned boundary. Pick the mode the shot needs. [Studio reference and submission rules](STUDIO-MCP.md#reviewed-provider-contract)
- **Generate new take** starts the review/submission flow. Check the frozen prompt and selected assets before approving. If the Studio connection is missing, you can still edit the shot offline.
- Click a take thumbnail to preview it. Use **Use in cut** to change the selected video, or **Use as anchor** for an image. Changing the preview alone does not change the cut.
- For narration, dialogue or effects, enter the ElevenLabs key in **Settings → General → Generation**. Open **Audio** or **Add to scene → Audio cue → Generate audio…**. Audition the result and choose **Place cue** to add it as Voice or SFX. The generated audio stays available for reuse in the Library.
- Choose the right-edge **Agent** icon to discuss the selected shot. It shares the drawer with Inspector. Review **Context** before sending and use `@` to include the concept you want to discuss. [Agent chat and privacy](AGENT_CHAT.md)

## Sequencer

![Sequencer with a picture preview and separate V1 Picture, Voice and SFX lanes](images/sequencer.webp)

1. Open **Sequencer** from the rail or **Open sequencer** from a shot. Choose one scene to cut it in isolation, or **All scenes** for the collection. Scene audio and collection audio have separate timelines.
2. Click the ruler to seek. Drag a picture clip to a new position, or select a video and use its trim and split controls. **Add black gap** adds a timed space without a media file.
3. Place audio with **Add Voice…** or **Add SFX…**. Drag it along the timeline, including across a picture cut. Moving picture does not move those audio placements.
4. Choose **FilmCraft export → Export to FilmCraft…** to carry picture trims, gaps, Voice and SFX into an editable package. Open `Storycraft.otio` in FilmCraft and keep its `media/` folder beside it. A Voice placement mutes the whole original audio of each overlapping picture clip; that source audio is included on a muted track you can restore in FilmCraft. Added SFX do not trigger that mute.
5. **Export MP4** makes a picture review file using the selected videos’ embedded sound. It does not mix the added Voice or SFX lanes.

[Full Sequencer controls and export requirements](SEQUENCER.md)

## Concepts

![Concepts Graph connecting North Pier to a lantern and a skiff, each with reference art](images/concepts.webp)

- In **List**, choose a category and search by concept name. **New concept** creates a reusable entry for a character, prop, location, style or moodboard. Give it useful notes and attach reference images or audio as needed.
- Use **Graph** to read how concepts relate; select a node or connection to inspect it. A relationship adds story context. It does not attach its media to a generation request.
- Type `@` in a shot prompt and pick the matching concept. Review the selected media variant separately: changing a concept’s default image does not replace a variant already pinned to a shot.

## Library

![Library with type filters, search, an Import media button, and a grid of demo assets](images/library.webp)

- Use **Import media**, or filter existing assets with **Images**, **Videos**, **Audio** or the search field. Play a video from its poster without leaving the Library.
- Open **…** on a card for **Add to storyboard**, **Export original** or **Open original**. An image’s menu also offers **Set as concept default…**.
- When there are generation records, open **Generation activity** to see pending work and items that need attention. Check **Details** on an interrupted request rather than generating another copy. Return to Production to select an imported take for the cut.

## Settings

![Settings General showing project import and export, a generation backend selector and an empty ElevenLabs key field](images/settings-general.webp)

Open the gear at the bottom of the rail. Press **Escape** to return to the workspace.

- **General → Project** holds the project name, notes and JSON import/export.
- **General → Generation** holds the backend and the ElevenLabs key. Enter the key here; it’s kept for the session. Don’t paste it into a prompt or project notes.
- **General → Local data** holds **UI scale** and **Reduce motion**. These preferences are saved in the workspace.

![Settings Agent showing Codex chat, External MCP and Responses API, with the Studio model catalog connection below](images/settings-agent.webp)

- **Agent** offers **Codex chat**, **External MCP**, and **Responses API**. Use the [setup guide](AGENT_CHAT.md) for supported sign-in, endpoint and credential settings.
- The **BFL Studio** section here connects a read-only model catalog for Codex chat. Set up [Studio generation](STUDIO-MCP.md) separately when you’re ready to submit work.

## If something is unavailable

| Symptom | First check |
| --- | --- |
| A project opens but a clip is missing. | Locate its linked media. Importing project JSON does not bundle the originals. |
| **Generate new take** is disabled or a request needs attention. | Inspect the required inputs and the [Studio connection](STUDIO-MCP.md). Recover the saved job before trying again. |
| Voice or effects are missing from the MP4. | Open the **FilmCraft export** for the cut and finish the layered mix there. |
| A desktop preview won’t open. | Check the archive, companion resources and [platform dependencies](DESKTOP_PREVIEWS.md). |
