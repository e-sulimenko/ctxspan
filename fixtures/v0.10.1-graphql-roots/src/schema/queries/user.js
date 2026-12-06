const {queryMixin} = require('../../helpers/crudSchemaMixins');
const {UserType} = require('../types/UserType');

const commonResolve = (parent, args, context) => context;

module.exports = {
  ...queryMixin({
    type: UserType,
    customTypeName: 'dataProviders',
    commonResolve,
  }),
  ...queryMixin({
    type: UserType,
    commonResolve,
  }),
};
