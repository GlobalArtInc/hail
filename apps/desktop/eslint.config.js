import js from '@eslint/js';
import jsxA11y from 'eslint-plugin-jsx-a11y';
import react from 'eslint-plugin-react';
import reactHooks from 'eslint-plugin-react-hooks';
import globals from 'globals';
import tseslint from 'typescript-eslint';
import noComments from './eslint-rules/no-comments.js';

const localRules = { rules: { 'no-comments': noComments } };

export default tseslint.config(
  { ignores: ['dist', 'node_modules', 'src-tauri'] },
  js.configs.recommended,
  {
    files: ['src/**/*.{ts,tsx}', 'vite.config.ts'],
    extends: [...tseslint.configs.strictTypeChecked, ...tseslint.configs.stylisticTypeChecked],
    languageOptions: {
      parserOptions: { projectService: true, tsconfigRootDir: import.meta.dirname },
      globals: { ...globals.browser },
    },
    plugins: { react, 'react-hooks': reactHooks, 'jsx-a11y': jsxA11y, local: localRules },
    settings: { react: { version: '19' } },
    rules: {
      ...reactHooks.configs.recommended.rules,
      ...jsxA11y.flatConfigs.strict.rules,
      'jsx-a11y/no-autofocus': ['error', { ignoreNonDOM: true }],
      'react/jsx-no-literals': ['error', { allowedStrings: ['·', '/', ':', '–'] }],
      'react/jsx-key': 'error',
      'local/no-comments': 'error',
      '@typescript-eslint/consistent-type-definitions': ['error', 'interface'],
      '@typescript-eslint/consistent-type-imports': 'error',
      '@typescript-eslint/restrict-template-expressions': [
        'error',
        { allowNumber: true, allowBoolean: false, allowNullish: false },
      ],
      'no-restricted-syntax': [
        'error',
        {
          selector: ':not(TSTypeAliasDeclaration) > TSTypeLiteral',
          message: 'Inline object types are not allowed. Declare a named type or interface.',
        },
      ],
    },
  },
  {
    files: ['src/**/*.test.{ts,tsx}', 'src/test/**'],
    rules: {
      '@typescript-eslint/no-non-null-assertion': 'off',
      'react/jsx-no-literals': 'off',
    },
  },
  {
    files: ['eslint.config.js', 'eslint-rules/**/*.js'],
    languageOptions: { globals: { ...globals.node } },
    plugins: { local: localRules },
    rules: { 'local/no-comments': 'error' },
  },
);
