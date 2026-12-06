const {queryMixin} = require('../../helpers/crudSchemaMixins');
const {AccountType} = require('../types/AccountType');

// Default picks (`get`, `list`) plus one explicit extension.
module.exports = {
  ...queryMixin({
    type: AccountType,
    commonResolve(parent, args, context) {
      return context;
    },
    extensions: {
      count: {
        resolve() {
          return 1;
        },
      },
    },
  }),
};
