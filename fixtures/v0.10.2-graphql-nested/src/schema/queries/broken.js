const {queryMixin} = require('../../helpers/crudSchemaMixins');
const {BrokenType} = require('../types/BrokenType');

const extra = {
  stamp: {
    resolve() {
      return 3;
    },
  },
};

// A local `...ident` spread is expanded; an unreadable `...require` is not.
module.exports = {
  ...queryMixin({
    type: BrokenType,
    extensions: {
      safe: {
        resolve() {
          return 1;
        },
      },
      ...extra,
      ...require('./missing/resolvers'),
    },
  }),
};
