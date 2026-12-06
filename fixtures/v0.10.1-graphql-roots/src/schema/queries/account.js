const {queryMixin} = require('../../helpers/crudSchemaMixins');
const {AccountType} = require('../types/AccountType');
const AccountService = require('../../services/AccountService');

module.exports = {
  ...queryMixin({
    type: AccountType,
    commonResolve(parent, args, context) {
      return context;
    },
    extensions: {
      count: {
        resolve() {
          return new AccountService().count({});
        },
      },
      getById: {
        resolve(parent, args) {
          return new AccountService().getById(args.id);
        },
      },
    },
  }),
};
