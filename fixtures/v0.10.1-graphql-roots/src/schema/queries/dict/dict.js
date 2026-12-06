const {queryMixin} = require('../../../helpers/crudSchemaMixins');
const {DictType} = require('../../types/DictType');

module.exports = {
  ...queryMixin({
    type: DictType,
    commonResolve: (parent, args, context) => context,
  }),
};
