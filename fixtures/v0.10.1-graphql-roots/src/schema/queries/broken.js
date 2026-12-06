const {queryMixin} = require('../../helpers/crudSchemaMixins');
const BrokenType = require('../types/BrokenType');

// The type is built by a factory whose name is not provably its first
// parameter, so the namespace is not emitted (false negative over false
// positive) and its extensions are not promoted.
module.exports = {
  ...queryMixin({
    type: BrokenType,
    commonResolve: (parent, args, context) => context,
    extensions: {
      leak: {
        resolve() {
          return 1;
        },
      },
    },
  }),
};
