const UnknownType = require('../types/UnknownType');
const {queryMixin} = require('../../helpers/crudSchemaMixins');

// The service proves no model: the leaf stays `no_data`, no edge is invented.
module.exports = {
  ...queryMixin({
    commonResolve(parent, args, context) {
      return context;
    },
    type: UnknownType,
    pickedQueries: ['list'],
  }),
};
