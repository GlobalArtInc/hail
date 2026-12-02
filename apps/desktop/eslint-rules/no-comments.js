export default {
  meta: {
    type: 'problem',
    schema: [],
    messages: { comment: 'Comments are not allowed in code.' },
  },
  create(context) {
    return {
      Program() {
        for (const comment of context.sourceCode.getAllComments()) {
          context.report({ loc: comment.loc, messageId: 'comment' });
        }
      },
    };
  },
};
