import { Extension, type Editor, type Range } from '@tiptap/core';
import { PluginKey } from '@tiptap/pm/state';
import Suggestion from '@tiptap/suggestion';
import { clock } from '../clock.svelte';
import { comboLabel } from '../shortcuts.svelte';
import { planner } from '../planner.svelte';
import { store } from '../store.svelte';
import { ui } from '../ui.svelte';
import { databases } from '../databases.svelte';
import { insertFiles, insertImage, pickImageFile } from './images';
import { rank, suggestionRenderer, type MenuEntry } from './suggestion.svelte';
import { iconText } from '../page-icon';
import { searchText, t } from '../i18n';
import { fmt } from '../i18n/format';

const clear = (editor: Editor, range: Range) => editor.chain().focus().deleteRange(range);

/** The caret's position on screen, for anchoring popovers. */
function caretRect(editor: Editor): DOMRect {
  const c = editor.view.coordsAtPos(editor.state.selection.from);
  return new DOMRect(c.left, c.top, 0, c.bottom - c.top);
}

/** Inserts an inline link to a just-created assignment or event. */
function linkCreated(editor: Editor, kind: 'assignment' | 'event') {
  return (id: string) => {
    if (editor.isDestroyed) return;
    editor
      .chain()
      .focus()
      .insertContent([{ type: 'mention', attrs: { id, kind } }, { type: 'text', text: ' ' }])
      .run();
  };
}

type SlashGroup = 'basic' | 'media' | 'database' | 'advanced' | 'inline' | 'embeds' | 'planner' | 'study';
/** The "/" menu's sections and what each is called (matching Notion's / menu). */
export const SLASH_GROUP_LABELS: Record<SlashGroup, string> = {
  basic: 'Basic blocks',
  media: 'Media',
  database: 'Database',
  advanced: 'Advanced blocks',
  inline: 'Inline',
  embeds: 'Embeds',
  planner: t('editor.slash.group.planner'),
  study: t('editor.slash.group.study'),
};

const ITEMS: (MenuEntry & { group: SlashGroup })[] = [
  {
    id: 'text',
    group: 'basic',
    title: t('editor.blockType.paragraph'),
    description: t('editor.slash.text.description'),
    icon: 'text',
    keywords: searchText('editor.blockType.paragraph', 'editor.slash.text.keywords'),
    run: (e, r) => clear(e, r).setParagraph().run(),
  },
  {
    id: 'h1',
    group: 'basic',
    title: t('editor.blockType.h1'),
    description: t('editor.slash.h1.description'),
    label: t('editor.slash.h1.glyph'),
    hint: '#',
    keywords: searchText('editor.blockType.h1', 'editor.slash.h1.keywords'),
    run: (e, r) => clear(e, r).setHeading({ level: 1 }).run(),
  },
  {
    id: 'h2',
    group: 'basic',
    title: t('editor.blockType.h2'),
    description: t('editor.slash.h2.description'),
    label: t('editor.slash.h2.glyph'),
    hint: '##',
    keywords: searchText('editor.blockType.h2', 'editor.slash.h2.keywords'),
    run: (e, r) => clear(e, r).setHeading({ level: 2 }).run(),
  },
  {
    id: 'h3',
    group: 'basic',
    title: t('editor.blockType.h3'),
    description: t('editor.slash.h3.description'),
    label: t('editor.slash.h3.glyph'),
    hint: '###',
    keywords: searchText('editor.blockType.h3', 'editor.slash.h3.keywords'),
    run: (e, r) => clear(e, r).setHeading({ level: 3 }).run(),
  },
  {
    id: 'h4',
    group: 'basic',
    title: 'Heading 4',
    description: 'Small subsection heading',
    label: 'H4',
    hint: '####',
    keywords: 'heading 4 h4 title subheading 標題4 標題四',
    run: (e, r) => clear(e, r).setHeading({ level: 4 }).run(),
  },
  {
    id: 'h5',
    group: 'basic',
    title: 'Heading 5',
    description: 'Compact subsection heading',
    label: 'H5',
    hint: '#####',
    keywords: 'heading 5 h5 title subheading 標題5 標題五',
    run: (e, r) => clear(e, r).setHeading({ level: 5 }).run(),
  },
  {
    id: 'todo',
    group: 'basic',
    title: t('editor.blockType.taskList'),
    description: t('editor.slash.todo.description'),
    icon: 'todo',
    hint: '[]',
    keywords: searchText('editor.blockType.taskList', 'editor.slash.todo.keywords'),
    run: (e, r) => clear(e, r).toggleTaskList().run(),
  },
  {
    id: 'bullet',
    group: 'basic',
    title: t('editor.blockType.bulletList'),
    description: t('editor.slash.bullet.description'),
    icon: 'list',
    hint: '-',
    keywords: searchText('editor.blockType.bulletList', 'editor.slash.bullet.keywords'),
    run: (e, r) => clear(e, r).toggleBulletList().run(),
  },
  {
    id: 'numbered',
    group: 'basic',
    title: t('editor.blockType.orderedList'),
    description: t('editor.slash.numbered.description'),
    icon: 'list-ordered',
    hint: '1.',
    keywords: searchText('editor.blockType.orderedList', 'editor.slash.numbered.keywords'),
    run: (e, r) => clear(e, r).toggleOrderedList().run(),
  },
  {
    id: 'toggle',
    group: 'basic',
    title: t('editor.slash.toggle.title'),
    description: t('editor.slash.toggle.description'),
    icon: 'toggle',
    keywords: searchText('editor.slash.toggle.title', 'editor.slash.toggle.keywords'),
    // New toggles start open so Enter in the summary moves into the body.
    run: (e, r) => clear(e, r).setParagraph().setDetails().updateAttributes('details', { open: true }).run(),
  },
  {
    id: 'quote',
    group: 'basic',
    title: t('editor.blockType.blockquote'),
    description: t('editor.slash.quote.description'),
    icon: 'quote',
    hint: '>',
    keywords: searchText('editor.blockType.blockquote', 'editor.slash.quote.keywords'),
    run: (e, r) => clear(e, r).setParagraph().toggleBlockquote().run(),
  },
  {
    id: 'callout',
    group: 'basic',
    title: t('editor.blockType.callout'),
    description: t('editor.slash.callout.description'),
    icon: 'callout',
    keywords: searchText('editor.blockType.callout', 'editor.slash.callout.keywords'),
    run: (e, r) => clear(e, r).setParagraph().setCallout().run(),
  },
  {
    id: 'divider',
    group: 'basic',
    title: t('editor.slash.divider.title'),
    description: t('editor.slash.divider.description'),
    icon: 'divider',
    hint: '---',
    keywords: searchText('editor.slash.divider.title', 'editor.slash.divider.keywords'),
    run: (e, r) => clear(e, r).setHorizontalRule().run(),
  },
  {
    id: 'code',
    group: 'basic',
    title: t('editor.blockType.codeBlock'),
    description: t('editor.slash.code.description'),
    icon: 'code',
    hint: '```',
    keywords: searchText('editor.blockType.codeBlock', 'editor.slash.code.keywords'),
    run: (e, r) => clear(e, r).setCodeBlock().run(),
  },
  {
    id: 'math',
    group: 'basic',
    title: t('editor.slash.math.title'),
    description: t('editor.slash.math.description'),
    icon: 'sigma',
    hint: '$$',
    keywords: searchText('editor.slash.math.title', 'editor.slash.math.keywords'),
    run: (e, r) => clear(e, r).insertMathBlock().run(),
  },
  {
    id: 'inline-math',
    group: 'basic',
    title: t('editor.slash.inlineMath.title'),
    description: t('editor.slash.inlineMath.description'),
    icon: 'function',
    hint: comboLabel('Mod+Shift+KeyE'),
    keywords: searchText('editor.slash.inlineMath.title', 'editor.slash.inlineMath.keywords'),
    run: (e, r) => clear(e, r).insertInlineMath().run(),
  },
  {
    id: 'table',
    group: 'basic',
    title: t('editor.slash.table.title'),
    description: t('editor.slash.table.description'),
    icon: 'table',
    keywords: searchText('editor.slash.table.title', 'editor.slash.table.keywords'),
    run: (e, r) => clear(e, r).insertTable({ rows: 3, cols: 3, withHeaderRow: true }).run(),
  },
  {
    id: 'columns-2',
    group: 'advanced',
    title: '2 columns',
    description: 'Create 2 columns of blocks side by side',
    icon: 'col-plus',
    keywords: '2 columns 2col two columns layout split 兩欄 分欄 欄位',
    run: (e, r) => clear(e, r).setColumns(2).run(),
  },
  {
    id: 'columns-3',
    group: 'advanced',
    title: '3 columns',
    description: 'Create 3 columns of blocks side by side',
    icon: 'col-plus',
    keywords: '3 columns 3col three columns layout split 三欄 分欄 欄位',
    run: (e, r) => clear(e, r).setColumns(3).run(),
  },
  {
    id: 'columns-4',
    group: 'advanced',
    title: '4 columns',
    description: 'Create 4 columns of blocks side by side',
    icon: 'col-plus',
    keywords: '4 columns 4col four columns layout split 四欄 分欄 欄位',
    run: (e, r) => clear(e, r).setColumns(4).run(),
  },
  {
    id: 'columns-5',
    group: 'advanced',
    title: '5 columns',
    description: 'Create 5 columns of blocks side by side',
    icon: 'col-plus',
    keywords: '5 columns 5col five columns layout split 五欄 分欄 欄位',
    run: (e, r) => clear(e, r).setColumns(5).run(),
  },
  {
    id: 'toggle-h1',
    group: 'advanced',
    title: 'Toggle heading 1',
    description: 'Collapsible large section heading',
    label: '▸H1',
    hint: '# >',
    keywords: 'toggle heading 1 h1 collapsible 折疊標題 摺疊標題',
    run: (e, r) => clear(e, r).setToggleHeading(1).run(),
  },
  {
    id: 'toggle-h2',
    group: 'advanced',
    title: 'Toggle heading 2',
    description: 'Collapsible medium section heading',
    label: '▸H2',
    hint: '## >',
    keywords: 'toggle heading 2 h2 collapsible 折疊標題 摺疊標題',
    run: (e, r) => clear(e, r).setToggleHeading(2).run(),
  },
  {
    id: 'toggle-h3',
    group: 'advanced',
    title: 'Toggle heading 3',
    description: 'Collapsible small section heading',
    label: '▸H3',
    hint: '### >',
    keywords: 'toggle heading 3 h3 collapsible 折疊標題 摺疊標題',
    run: (e, r) => clear(e, r).setToggleHeading(3).run(),
  },
  {
    id: 'toc',
    group: 'advanced',
    title: 'Table of contents',
    description: 'Show an outline of your page headings',
    icon: 'list',
    keywords: 'table of contents toc outline 目錄',
    run: (e, r) => clear(e, r).insertTableOfContents().run(),
  },
  {
    id: 'breadcrumb',
    group: 'advanced',
    title: 'Breadcrumb',
    description: 'Show the current page location',
    icon: 'chevron-right',
    keywords: 'breadcrumb path location 麵包屑 路徑',
    run: (e, r) => clear(e, r).insertBreadcrumb().run(),
  },
  {
    id: 'mermaid',
    group: 'advanced',
    title: 'Code - Mermaid',
    description: 'Write a Mermaid diagram block',
    icon: 'code',
    keywords: 'mermaid diagram flowchart sequence code 圖表 流程圖',
    run: (e, r) => clear(e, r).setCodeBlock({ language: 'mermaid' }).run(),
  },
  {
    id: 'video',
    group: 'media',
    title: 'Video',
    description: 'Embed from YouTube, Vimeo, or video URL',
    icon: 'play',
    keywords: 'video youtube vimeo mp4 影片',
    run: (e, r) => clear(e, r).insertEmbedBlock('video').run(),
  },
  {
    id: 'audio',
    group: 'media',
    title: 'Audio',
    description: 'Embed an audio recording or link',
    icon: 'volume',
    keywords: 'audio mp3 podcast sound 音訊 錄音',
    run: (e, r) => clear(e, r).insertEmbedBlock('audio').run(),
  },
  {
    id: 'web-bookmark',
    group: 'media',
    title: 'Web bookmark',
    description: 'Save a link as a visual bookmark card',
    icon: 'bookmark',
    keywords: 'web bookmark link url card 書籤 網址',
    run: (e, r) => clear(e, r).insertWebBookmark().run(),
  },
  {
    id: 'embed',
    group: 'embeds',
    title: 'Embed',
    description: 'Embed a webpage, Figma, Loom, or iframe',
    icon: 'globe',
    keywords: 'embed iframe url figma loom 內嵌',
    run: (e, r) => clear(e, r).insertEmbedBlock('embed').run(),
  },
  {
    id: 'link-to-page',
    group: 'basic',
    title: 'Link to page',
    description: 'Insert a block link to an existing page',
    icon: 'page',
    keywords: 'link to page subpage 連結頁面',
    run: (e, r) => {
      clear(e, r).run();
      const rect = caretRect(e);
      const pages = Array.from(store.byId.values())
        .filter((p) => !p.deletedAt && p.id !== store.currentId)
        .slice(0, 30);
      ui.openMenu({
        x: rect.left,
        y: rect.bottom + 6,
        items: pages.map((p) => ({
          label: p.title || t('common.untitled'),
          icon: 'page',
          action: () => {
            if (!e.isDestroyed) e.chain().focus().insertContent([{ type: 'pageLink', attrs: { id: p.id } }, { type: 'paragraph' }]).run();
          },
        })),
      });
    },
  },
  {
    id: 'image',
    group: 'media',
    title: t('editor.slash.image.title'),
    description: t('editor.slash.image.description'),
    icon: 'image',
    keywords: searchText('editor.slash.image.title', 'editor.slash.image.keywords'),
    run: (e, r) => {
      clear(e, r).run();
      void pickImageFile().then((file) => file && insertImage(e, file));
    },
  },
  {
    id: 'file',
    group: 'media',
    title: t('editor.slash.file.title'),
    description: t('editor.slash.file.description'),
    icon: 'paperclip',
    keywords: searchText('editor.slash.file.title', 'editor.slash.file.keywords'),
    run: (e, r) => {
      clear(e, r).run();
      ui.pickFile(caretRect(e), (files) => insertFiles(e, files));
    },
  },
  {
    id: 'assignment',
    group: 'planner',
    title: t('editor.slash.assignment.title'),
    description: t('editor.slash.assignment.description'),
    icon: 'assignment',
    keywords: searchText('editor.slash.assignment.title', 'editor.slash.assignment.keywords'),
    run: (e, r) => {
      clear(e, r).run();
      ui.assignmentSheet = { id: null, draft: {}, onCreated: linkCreated(e, 'assignment') };
    },
  },
  {
    id: 'event',
    group: 'planner',
    title: t('editor.slash.event.title'),
    description: t('editor.slash.event.description'),
    icon: 'calendar',
    keywords: searchText('editor.slash.event.title', 'editor.slash.event.keywords'),
    run: (e, r) => {
      clear(e, r).run();
      ui.eventSheet = {
        id: null,
        draft: { startDate: clock.today, endDate: clock.today },
        onCreated: linkCreated(e, 'event'),
      };
    },
  },
  {
    id: 'page',
    group: 'basic',
    title: t('editor.slash.page.title'),
    description: t('editor.slash.page.description'),
    icon: 'page-plus',
    keywords: searchText('editor.slash.page.title', 'editor.slash.page.keywords'),
    run: (e, r) => {
      clear(e, r).run();
      const parent = store.currentId;
      void store.create(parent, { open: false }).then((meta) => {
        if (!meta || e.isDestroyed) return;
        e.chain().focus().insertContent({ type: 'pageLink', attrs: { id: meta.id } }).run();
        store.open(meta.id);
        ui.focusTitle = meta.id;
      });
    },
  },
  {
    id: 'database',
    group: 'database',
    title: 'Database - Inline',
    description: t('editor.slash.database.description'),
    icon: 'database',
    keywords: searchText('editor.slash.database.title', 'editor.slash.database.keywords') + ' inline table view board gallery list calendar timeline chart form',
    run: (e, r) => {
      clear(e, r).run();
      ui.newDatabase = {
        parentId: store.currentId,
        onCreated: (id) => {
          if (!e.isDestroyed) e.chain().focus().insertContent([{ type: 'databaseBlock', attrs: { id } }, { type: 'paragraph' }]).run();
        },
      };
    },
  },
  {
    id: 'database-full',
    group: 'database',
    title: 'Database - Full page',
    description: 'Create a full-page database as a subpage',
    icon: 'database',
    keywords: 'database full page fullpage table board gallery database 表單 資料庫',
    run: (e, r) => {
      clear(e, r).run();
      ui.newDatabase = {
        parentId: store.currentId,
        onCreated: (id) => {
          if (!e.isDestroyed) e.chain().focus().insertContent([{ type: 'pageLink', attrs: { id } }, { type: 'paragraph' }]).run();
        },
      };
    },
  },
  {
    id: 'form-database',
    group: 'database',
    title: 'Form',
    description: 'Create a database with a Form view for submissions',
    icon: 'list',
    keywords: 'form survey questionnaire database intake 表單 問卷',
    run: (e, r) => {
      clear(e, r).run();
      ui.newDatabase = {
        parentId: store.currentId,
        onCreated: async (id) => {
          const views = databases.views(id);
          if (views.length) {
            await databases.changeViewType(id, views[0].id, 'form');
            databases.renameView(id, views[0].id, 'Form');
          }
          if (!e.isDestroyed) e.chain().focus().insertContent([{ type: 'databaseBlock', attrs: { id } }, { type: 'paragraph' }]).run();
        },
      };
    },
  },
  {
    id: 'linked-database',
    group: 'database',
    title: 'Linked view of data source',
    description: t('editor.slash.linkedDatabase.description'),
    icon: 'database',
    keywords: searchText('editor.slash.linkedDatabase.title', 'editor.slash.linkedDatabase.keywords') + ' linked view database table board gallery list calendar timeline',
    run: (e, r) => {
      clear(e, r).run();
      const rect = caretRect(e);
      const list = databases.list;
      ui.openMenu({
        x: rect.left,
        y: rect.bottom + 6,
        items: list.length
          ? [
              { header: t('editor.slash.linkedDatabase.menuHeader') },
              ...list.map((d) => ({
                label: d.title || t('common.untitledDatabase'),
                icon: 'database',
                hint: iconText(d.icon) || undefined,
                action: () => {
                  if (!e.isDestroyed) e.chain().focus().insertContent([{ type: 'databaseBlock', attrs: { id: d.id } }, { type: 'paragraph' }]).run();
                },
              })),
            ]
          : [{ label: t('editor.slash.linkedDatabase.none'), icon: 'plus', action: () => (ui.newDatabase = { parentId: null }) }],
      });
    },
  },
  {
    id: 'link',
    group: 'inline',
    title: 'Mention a page or data source',
    description: t('editor.slash.link.description'),
    icon: 'at',
    hint: '@',
    keywords: searchText('editor.slash.link.title', 'editor.slash.link.keywords') + ' mention page data source',
    run: (e, r) => clear(e, r).insertContent('@').run(),
  },
  {
    id: 'flashcard',
    group: 'study',
    title: t('editor.slash.flashcard.title'),
    description: t('editor.slash.flashcard.description'),
    icon: 'cards',
    keywords: searchText('editor.slash.flashcard.title', 'editor.slash.flashcard.keywords'),
    run: (e, r) => clear(e, r).insertFlashcard().run(),
  },
  {
    id: 'date',
    group: 'inline',
    title: t('editor.slash.date.title'),
    description: fmt.date(new Date(), { dateStyle: 'long' }),
    icon: 'calendar',
    keywords: searchText('editor.slash.date.title', 'editor.slash.date.keywords'),
    run: (e, r) =>
      clear(e, r)
        .insertContent(fmt.date(new Date(), { dateStyle: 'long' }) + ' ')
        .run(),
  },
];

const GROUP_ORDER: SlashGroup[] = ['basic', 'media', 'database', 'advanced', 'inline', 'embeds', 'planner', 'study'];
export const SLASH_ITEMS: MenuEntry[] = GROUP_ORDER.flatMap((g) =>
  ITEMS.filter((i) => i.group === g).map((i) => ({ ...i, groupLabel: SLASH_GROUP_LABELS[i.group] })),
);

export const SlashCommand = Extension.create({
  name: 'slashCommand',
  addProseMirrorPlugins() {
    return [
      Suggestion<MenuEntry, MenuEntry>({
        editor: this.editor,
        pluginKey: new PluginKey('slashCommand'),
        char: '/',
        allow: ({ state, range }) => {
          const $from = state.doc.resolve(range.from);
          return $from.parent.type.name !== 'codeBlock' && !$from.parent.type.spec.code;
        },
        items: ({ query }) =>
          query ? rank(SLASH_ITEMS, query, 12).map((i) => ({ ...i, group: undefined })) : SLASH_ITEMS,
        command: ({ editor, range, props }) => props.run(editor, range),
        render: suggestionRenderer(t('editor.slash.empty')),
      }),
    ];
  },
});
